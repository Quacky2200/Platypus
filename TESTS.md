# Platypus — Test Plan

The tests we work towards, milestone by milestone. Each test has an ID (e.g. `M1-SCR-02`) that [TODO.md](TODO.md) refers to. A milestone is **done** when all of its tests pass in CI.

See [DESIGN.md](DESIGN.md) for the architecture these tests check.

---

## Test kinds

| Kind | Tool | Where | Runs in CI |
|---|---|---|---|
| **Unit** | `cargo test` | inside each crate (`#[cfg(test)]`) | Yes |
| **Integration** | `cargo test` | `crates/*/tests/` | Yes |
| **JS unit** | `bun test` | `js/editor-ui/test/` only (the editor sources; `js/engine`, `js/react` and their tests were removed with QuickJS on 2026-10-28) | No |
| **Headless render** | `cargo test` + wgpu offscreen | `crates/platypus_render/tests/` | Yes (software adapter if no GPU) |
| **Golden image** | headless render compared to a reference PNG with tolerance | `tests/golden/` | Yes |
| **Benchmark** | `criterion` | `crates/*/benches/` | Tracked, warns on regression; doesn't fail |
| **Manual** | a person runs the app | listed in TODO.md | No |

### Conventions
- Headless tests must not open a window. Rendering tests draw to an offscreen texture and read it back.
- If no GPU adapter is available, headless tests fall back to a software adapter (WARP on Windows, llvmpipe on Linux). Tests that truly need a GPU are marked `#[ignore]` and run locally.
- Golden images live in `tests/golden/<test-id>.png`. Updating them is an explicit step (`PLATYPUS_UPDATE_GOLDEN=1 cargo test`), never automatic. Each run also writes its renders to `tests/output/` (git-ignored).
- Test fixtures (tiny TS bundles, glTF files) live in `tests/fixtures/`.

---

## M1 — Hello Platypus (scaffold)

### Workspace and build
| ID | Kind | Checks |
|---|---|---|
| M1-BLD-01 | CI | `cargo build --workspace` succeeds on Windows and Linux. |
| M1-BLD-02 | CI | `cargo clippy --workspace -- -D warnings` and `cargo fmt --check` pass. |
| M1-BLD-03 | CI | `bun install && bun run build` produces `editor/build/game.js` (the examples are built by `platypus-build`, `M9-TS-1850`). (No longer applies: the Bun build and `bun run build` were removed with QuickJS on 2026-10-28.) |
| M1-BLD-04 | CI | `bun run typecheck` passes: `tsc --noEmit` for the JS packages, the editor and the fixtures, then `platypus-build check ../examples --tsc` for the examples (20 built, 0 failed). |

### Platform
| ID | Kind | Checks |
|---|---|---|
| M1-PLT-01 | Integration | The `Platform` layer can be created and destroyed without opening a window (headless mode). |
| M1-PLT-02 | Unit | winit events convert to Platypus input events (key down/up, mouse move, resize, close). |
| M1-PLT-03 | Manual | `cargo run -p platypus_app -- examples/hello` opens a window; closing it exits cleanly with code 0. |

### Rendering
| ID | Kind | Checks |
|---|---|---|
| M1-RND-01 | Headless | A wgpu device can be created (hardware or software fallback). |
| M1-RND-02 | Golden | Clearing an offscreen 64×64 target to a set colour reads back that exact colour. |
| M1-RND-03 | Headless | Resizing the surface/target to 0×0 (minimized window) doesn't panic. |

### Scripting
| ID | Kind | Checks |
|---|---|---|
| M1-SCR-01 | Unit | The QuickJS backend loads a bundle and evaluates `1 + 1` to `2`. |
| M1-SCR-02 | Unit | A JS syntax error returns `Err` with file/line info. It doesn't panic. |
| M1-SCR-03 | Unit | A thrown JS exception returns `Err` with the message and stack. |
| M1-SCR-04 | Unit | `console.log` from JS reaches the Rust log with a `[script]` tag. |
| M1-SCR-05 | Unit | `reset()` wipes globals: a global set before reset is `undefined` afterwards. |
| M1-SCR-06 | Unit | JS can queue ops and Rust receives them in order via `drain_ops()`. |
| M1-SCR-07 | Unit | Strings with non-ASCII text (`"héllo 世界 🎮"`) cross the boundary in both directions unchanged. |
| M1-SCR-08 | Integration | The `ScriptRuntime` trait test suite is generic, so every future backend runs the same tests. |

### Components (minimal)
| ID | Kind | Checks |
|---|---|---|
| M1-CMP-01 | Integration | Loading `tests/fixtures/hello.js` registers a `Hello` component class. |
| M1-CMP-02 | Integration | The engine calls `onStart()` once and `onUpdate(dt)` each tick, looked up by `(component id, method name)`. |
| M1-CMP-03 | Integration | After 3 ticks the component has logged `hello` once and `tick` three times. |
| M1-CMP-04 | Integration | A component that throws in `onUpdate` is reported and disabled; other components keep running. |

---

## M2 — Boxes (React → Taffy → screen)

### Script runtime additions
| ID | Kind | Checks |
|---|---|---|
| M2-SCR-01 | Unit (conformance) | `setTimeout` callbacks fire on the first `tick(now)` at or after their due time, in due-time order; `clearTimeout` cancels. |
| M2-SCR-02 | Unit (conformance) | Promise reactions and `queueMicrotask` callbacks run before control returns to Rust. |
| M2-SCR-03 | Unit (conformance) | `__platypus_commit(ops)` arrives as one commit per call, in order, via `drain_commits()`; `reset()` drops pending commits. |

### Reconciler (JS)
| ID | Kind | Checks |
|---|---|---|
| M2-REC-01 | JS unit | Rendering `<box/>` emits `create` + `appendChild` ops. |
| M2-REC-02 | JS unit | Changing a prop emits only a `setStyle`/`setProp` op for that node, not a recreate. |
| M2-REC-03 | JS unit | Removing a child emits `remove`; reordering emits `insertBefore`. |
| M2-REC-04 | JS unit | One React commit produces exactly one op buffer flush. |
| M2-REC-05 | JS unit | Node IDs are numbers and never reused within a session. |

### UI tree and layout (Rust)
| ID | Kind | Checks |
|---|---|---|
| M2-UI-01 | Unit | Applying an op buffer builds the expected tree (parents, children, order). |
| M2-UI-02 | Unit | Invalid ops (unknown node ID) are reported and skipped; the tree stays valid. |
| M2-UI-03 | Unit | Changing the root size relayouts; percentage widths follow the new size. |
| M2-UI-04 | Unit | The draw list has one quad per visible box in paint order (parents before children, siblings in order); `display: none` and `opacity: 0` subtrees are skipped. |
| M2-STY-01 | Unit | Layout values parse: `10` → 10px, `"50%"`, `"auto"`, `"space-between"`, `"1fr 2fr"`; unknown properties warn and are ignored. |
| M2-STY-03 | Unit | CSS forms that ports use: the `flex` shorthand with grow, shrink and basis (`0 1 420px`, `2 30%`, `200px`), `aspect-ratio: 16/9`, `4 / 3`, `auto 2/1`, `auto`, and a bare `0` length in grid tracks (`minmax(0, 1fr)`). |
| M2-STY-02 | Unit | Colours parse: `#f80`, `#ff8800`, `#ff880080`, `rgb(255 136 0)`, `rgba(255,136,0,0.5)`, `transparent`; bad colours warn and keep the previous value. |
| M2-LAY-01 | Unit | Row flexbox: three 100px children in a 300px row land at x = 0, 100, 200. |
| M2-LAY-02 | Unit | `flexGrow`, `padding`, `margin`, `gap`, `justifyContent`, `alignItems` match the CSS spec on fixed cases. |
| M2-LAY-03 | Unit | Grid: a 3×3 grid places items in the right cells. |
| M2-LAY-04 | Unit | Layout only recomputes when something is dirty: a second `compute` with no changes does no work. |
| M2-LAY-05 | Unit | The same fixtures pass through the `LayoutEngine` trait, so a Yoga backend can run them later. |
| M2-UI-OP-01 | Integration | `UiTree::apply_ops` with typed `Op`s builds the same tree as the script arrays; `Op::decode` rejects bad arity, types and opcodes (`crates/web_ui_dom/tests/tree.rs`). |
| ~~M2-LAY-06~~ | Integration | A React render error unmounts the UI (with absolutely positioned boxes in it) and the tree still lays out: removing a node takes it off its containing block's out-of-flow list, so no cached layout visits it. (removed 2026-10-28: QuickJS removed) |
| M2-LAY-07 | Integration | Appending a child to a long column measures only the new text: the cost doesn't grow with the column's length, alone or inside a row flex item sized from its content. |
| M2-LAY-08 | Integration | An absolute box whose parent is static is placed in its containing block, as CSS says: in Fluid's menu bar (title without `position`), `left: 100%; bottom: 0` puts it at the absolute bar's right edge and bottom; with no insets it stays at its static position (the parent's content box) even when the containing block is the root. |
| M2-LAY-09 | Integration | In the same bar with a `position: relative` title, `left: 100%` / `bottom: 0`, `right: -8px` / `top: 0`, `right: 0` / `bottom: 0` and `left: 0` / `top: 0` place the 8x8 box against the title's padding box. |
| M2-LAY-10 | Integration | An empty 96x96 box in a 48x48 `overflow: hidden` box (a flex row, the default) shrinks to 48 wide like a CSS flex item (automatic minimum size 0); with `flexShrink: 0` or a `display: block` parent it keeps 96x96. |
| M2-LAY-11 | Integration | A static box with a transform (`rotate(0deg)`, `translate`), a filter (blur, colour, drop shadow), a backdrop filter, `perspective`, `transform-style: preserve-3d`, `will-change: transform` / `filter`, or `contain: paint` / `layout` / `content` is the containing block of its absolute child (`right: 0; bottom: 0` lands in its corner) and stays put (its `left` still ignored); `will-change: opacity`, `contain: size` / `style`, `opacity` and `transform: none` make none. |
| M2-LAY-12 | Integration | Adding and removing a transform or `will-change` by a class, or a filter by an inline style, moves the absolute child between the box and the root; a relative box keeps its insets with a transform. |

### Drawing
| ID | Kind | Checks |
|---|---|---|
| M2-DRW-01 | Golden | Three coloured boxes in a row render as expected. |
| M2-DRW-02 | Golden | Rounded corners and borders render as expected. |
| M2-DRW-03 | Headless | 2,000 boxes are drawn in a small, fixed number of draw calls (batched). |
| M2-DRW-04 | Golden | The same draw list at scale factor 2 renders at twice the pixel size. |
| M2-DRW-05 | Golden | Per-corner radii and borders, gradient fills, an image fill with `cover` and `contain`; repeated tiles; no-repeat edges don't bleed; missing or unsafe `url()`s fall back to the background colour. |
| M2-DRW-06 | Golden | Outer and inset box shadows with blur and spread, including on rounded boxes. |
| M2-DRW-07 | Golden | `filter: blur` blurs a box and its children; nothing outside the layer bounds changes. |
| M2-DRW-08 | Golden | `backdropFilter: blur` blurs only what's behind the box, clipped to its rounded shape. |
| M2-DRW-09 | Integration | Drawing skips subtrees scrolled out of a clipping container (beyond a margin), also below intermediate boxes; scrolling brings them back; a far-off box with a shadow is still drawn. |
| M2-DRW-10 | Integration | `backdropFilter: blur` reads only the backdrop inside the element's box: of two stacked glass boxes over a blue/orange split, each stays one even colour up to the shared edge (no colour bleeds in from the neighbour's side). |
| M2-DRW-11 | Integration | `radial-gradient(circle, transparent 44px, red 52px)` over white: clear inside 44px, a fade from transparent that never darkens (premultiplied interpolation), red outside 52px. |
| M2-DRW-12 | Pixel | A backdrop blur reflects the backdrop at the box edge instead of repeating the edge pixel: a white column 3 px inside the left edge reaches the edge pixel through two taps (about 0.092 of white, clamping gives 0.065). |
| M2-DRW-13 | Pixel | Absolute children placed by `left: 100%` and by `right: -8px` with `bottom: 0%` paint where their insets put them, outside a non-clipping parent. |
| M2-CPU-01 | Integration | The CPU renderer draws the same radial gradient: stops start at the first stop's radius, not the centre, and the fade from `transparent` is premultiplied. |
| M2-PLN-01 | Unit | The frame plan of two boxes: two instances in one `Draw` step after a `Clear` of the canvas, one texture, no layers or clips (no GPU). |
| M2-PLN-02 | Unit | A plan for a canvas seeded with the world has no `Clear` step. |
| M2-PLN-03 | Unit | A blurred, translucent layer: three textures (canvas, layer, blur scratch), a `Blur` step at the scaled sigma and a `Composite` onto the canvas at its opacity. |
| M2-PLN-04 | Unit | An `overflow: hidden` clip is one clip-table entry and its children's instances carry its index. |
| M2-PLN-05 | Unit | Text plans one glyph instance per visible glyph and queues the glyph pixels in the `GlyphCache` (not again on a second plan). |
| M2-PLN-06 | Unit | An image fill plans a `Draw` step naming its texture; an image the resources don't know is skipped. |
| M2-PLN-07 | Unit | `needs_backdrop` finds backdrop filters without planning. |
| M2-PLN-08 | Unit | A character the font lacks (glyph 0) is drawn as a red box of the font's own "NO GLYPH" letters stacked one per row, at least 0.34 em wide and as tall as the font's `.notdef`; all seven letters are cut out, every letter keeps its own pixels when the Y is redrawn (the L's foot runs under the Y), and the Y gets a tail down its middle. |
| M2-PLN-09 | Unit | Layers side by side (four rows at `opacity: 0.5`) take turns with one frame-sized texture (each cleared, then composited onto the canvas); two nested layers need two. |
| M2-GLES-01 | Integration | A GLES 3 context through EGL (ANGLE via `PLATYPUS_ANGLE_DIR`) clears an `SRGB8_ALPHA8` framebuffer and reads it back; skipped without an EGL driver. |
| M2-GLES-02 | Integration | Boxes with borders (solid, dashed, dotted, per-side colours), per-corner radii and linear, radial and conic gradients: the GLES executor matches the wgpu one pixel for pixel (within 6/255 on all but 0.2% of pixels). |
| M2-GLES-03 | Integration | Outer and inset box shadows match between the GLES and wgpu executors. |
| M2-GLES-04 | Integration | `overflow: hidden` clips with a rounded border (several children) match between the two executors. |
| M2-GLES-05 | Integration | Text at two sizes and colours, including dark text on light, matches between the two executors (the shared glyph cache, uploaded into the GLES pages). |
| M2-GLES-06 | Integration | Boxes and text at scale 2 and a rotated plane (the clip table's transforms) match between the two executors. |
| M2-GLES-07 | Integration | Background images match between the GLES and wgpu executors: an unrepeated PNG, a tiled one at a set size, `cover` with rounded corners, nearest-neighbour upscaling, and SVGs (`contain`, a set size over a colour). |
| M2-GLES-08 | Integration | Background images at scale 2 (a rounded tiled PNG and an SVG rasterized at twice the size) match between the two executors. |
| M2-GLES-09 | Integration | A translucent group (children composited once at 50%) and two blurred boxes match between the GLES and wgpu executors. |
| M2-GLES-10 | Integration | `drop-shadow()` (hard, and blurred) and eight colour filter functions (grayscale, brightness, contrast, hue-rotate, sepia, invert, saturate, opacity) match; a drop shadow at scale 1.5 (a shift between texels) too. |
| M2-GLES-11 | Integration | All 15 `mix-blend-mode`s over a gradient match between the two executors. |
| M2-GLES-12 | Integration | `backdrop-filter` blur on a rounded translucent box and `backdrop-filter: grayscale()` match between the two executors. |
| M2-GLES-13 | Integration | Alpha, luminance and repeated-dot `mask-image`s and a translucent layer inside a rounded `overflow: hidden` clip match between the two executors. |
| M2-GLES-14 | Integration | `render_over` seeds the canvas from a plain `RGBA8` target: a `backdrop-filter: blur()` box mixes the target's red and blue halves at their edge, far pixels round-trip unchanged, and an empty draw list leaves the target exactly as it was; `render_overlay` of the same box leaves the target untouched. |
| M2-GLES-14 | Integration | A new GLES renderer has compiled only the quad and blit programs; boxes and plain text add none and leave the colour glyph page unsized; a blurred box compiles the blur and composite programs once; with ANGLE linked in, the driver trim succeeds and the next frame's pixels are the same. |
| M2-GLES-15 | Unit | The GLES path trims the driver once, no sooner than a second after the first frame shown, and not with `PLATYPUS_GLES_TRIM=0`. |
| M2-GLES-16 | Integration | Two stacked `backdrop-filter: blur(10px) saturate(1.6)` glass boxes over a blue/orange split: the GLES executor reads only inside each box (even colour up to the shared edge) and matches the wgpu one. |
| M2-GLES-17 | Integration | A radial gradient from `transparent` 44px to red 52px matches between the two executors and fades without darkening. |
| M2-GLES-18 | Integration | An absolute dropdown in a static rounded `overflow: hidden` bar shows in full below it while one in a positioned bar is clipped at its height, the same in both executors. |
| M2-GLES-19 | Integration | After `release_canvases` (an idle window or layer gives back its frame-sized canvases and seed) the next `render_over` with a backdrop blur draws the same pixels, and `canvas_bytes` is 0 in between. |
| M2-GLES-20 | Unit | `platypus-app`'s light paths (GLES, CPU) skip identical frames only once the window has been visible 500 ms: frames presented while it is hidden (the first one, drawn before it shows) or just shown are not remembered, so they are presented again; hiding it starts over, a platform that can't tell counts as visible. A static UI (the crash dialog, `hello --no-fps`) is no longer black. |
| M2-KRN-01 | Integration | The CPU plan executor (`web_ui_render_cpu::plan`) draws boxes, solid, dashed and dotted borders, per-side colours and linear, radial and conic gradients as the GLES executor does (into a plain RGBA8 target; skipped without EGL). |
| M2-KRN-02 | Integration | Outer and inset box shadows match the GLES executor. |
| M2-KRN-03 | Integration | Children of a rounded `overflow: hidden` box are clipped as by the GLES executor. |
| M2-KRN-04 | Integration | Text at 1x, light on dark and dark on light, matches the GLES executor (the same glyph atlas, read on the CPU). |
| M2-KRN-05 | Integration | At scale 2, text, a rounded box, a rotated box and a box in a perspective plane match the GLES executor. |
| M2-KRN-06 | Integration | PNG and SVG background images (no-repeat, sized, cover, rounded, pixelated, contain, tiled), at 1x and 2x, match the GLES executor. |
| M2-KRN-07 | Integration | An opacity group and blurs of radius 8 or less (exact Gaussian taps) match the GLES executor. |
| M2-KRN-08 | Integration | Blurs past radius 8 (three box passes of the Gaussian's spread instead of its taps) stay within 10/255 of the GLES executor everywhere. |
| M2-KRN-09 | Integration | Drop shadows (hard, soft, at 1.5x) and the eight `filter` colour functions match the GLES executor. |
| M2-KRN-10 | Integration | The fifteen `mix-blend-mode`s match the GLES executor. |
| M2-KRN-11 | Integration | Backdrop blur and grayscale, and Fluid's stacked menu glass (no bleed between the boxes), match the GLES executor. |
| M2-KRN-12 | Integration | Alpha and luminance masks, a tiled mask and a translucent layer in a rounded clip match the GLES executor. |
| M2-KRN-13 | Unit | Two threads running jobs on one pool at once both finish, every band of each run once (the second caller draws its bands itself while the first's job runs). |
| M2-YUV-01 | Unit | The reference YUV conversion (web-ui `web_ui_core::yuv`): limited range 16 / 235 and full range 0 / 255 are black and white; BT.601 and BT.709 limited red and JPEG green give their colours, the same codes through the other matrix don't; 10-bit codes in both 16-bit layouts (`I420P10`, `P010`) give the 8-bit colours. |
| M2-YUV-02 | Unit | New YUV pictures are black in every layout, sized for their planes (odd sizes round chroma up); planes shorter than the picture are not valid. |
| M2-YUV-03 | Unit | A video picture published as planes reaches the image cache's upload as the producer's own allocation (no copy); a newer picture published before the renderer took the first replaces it (one upload). |
| M2-YUV-04 | Integration (GPU) | wgpu: an 8 x 8 test card in I420, NV12, I420P10 and P010, BT.601 limited / BT.709 full / BT.2020 limited, drawn as a background, is within 2 of the reference per channel; a newer picture of the same size is written into the same textures and shows. |
| M2-YUV-05 | Integration (GLES) | GLES: the same cards through the GLES YUV pass are within 2 of the reference; a newer picture of the same size shows (skipped without EGL). |
| M2-YUV-06 | Unit | The CPU executor's YUV kernel (bands on the pool, AVX2 build where the processor has it) equals the reference pixel for pixel in every layout, also at 99 x 77 over several bands. |
| M2-YUV-07 | Unit | Zero-copy registrations (`web_ui_core::gpu_frame`): the same device registered twice counts, another device while one is registered is ignored, the last drop ends it; a renderer's refusal turns shared pictures off for the process. |
| M2-BLEND-01 | Unit | `project.json` `blending` is `srgb` when left out (and isn't written back), `linear` and `srgb` are kept, an unknown value warns and means `srgb`. |
| M2-BLEND-02 | Unit | The plan premultiplies colours in the frame's blending space (`rgba(128,128,128,0.5)`: 0.251 in sRGB, 0.108 in linear light) and encodes the clear colour for an sRGB canvas; `FramePlan::blending` says which. |
| M2-BLEND-03 | Integration | `examples/alpha-probe` (25% white fill and borders, square and rounded, 50% red, a 25% black border over it, glass over a backdrop blur, over `#3060c0`) gives the browser's values (100,136,208; 152,48,96; 114,36,72; the field inside borders) within 1 on wgpu and on GLES into sRGB and plain targets, by default. |
| M2-BLEND-04 | Integration | With `Blending::Linear` the probe keeps the linear-light values (142,157,210; 191,69,141; 167,59,123) on every executor. |
| M2-BLEND-05 | Integration | An opacity group, `filter: opacity()` and a gradient to transparent white each give (255 + field) / 2 in sRGB; an opaque gradient's midpoint is (128,0,128) in both modes; the opacity group in linear light is (190,199,228). |
| M2-BLEND-06 | Integration | A hard 50% black spread shadow halves the field in sRGB; `filter: blur()` averages sRGB values (white on black just inside the edge: 136 in sRGB, 193 in linear light). |
| M2-BLEND-07 | Integration | An image drawn texel for texel keeps its file's colours on sRGB and linear canvases, on wgpu and GLES. |
| M2-BLEND-08 | Integration | Text coverage blends in sRGB: white text on black and black text on white both carry less light than in linear light, and covered pixels stay the text colour. |
| M2-BLEND-09 | Integration | The CPU renderer gives the probe's sRGB values (it always blends in sRGB). |
| M2-BLEND-10 | Unit | The app draws screen UI over a copy of the world when blending in sRGB onto an sRGB-encoding target (not in linear, onto a plain target, or with nothing to draw), and the FPS counter joins the frame's list, under a scale transform when its scale differs. |
| M2-BLEND-11 | Integration | 25% white over a `#3060c0` world with `render_over` gives 100,136,208 in sRGB and 142,157,210 in linear light; `render_overlay` onto an sRGB target gives the linear-light value in either mode. |
| M2-THEME-01 | Unit | The settings portal's `color-scheme` maps 1 to dark, 2 to light and 0 (or an unknown number) to no preference, through `ReadOne`'s variant and `Read`'s doubly wrapped one alike (another type gives nothing); `gsettings` `'prefer-dark'` / `'prefer-light'` / `'default'` map the same and other output is ignored. |
| M2-THEME-02 | Unit | A stored system scheme wins over the window's (winit) theme, `set_system_scheme` reports only real changes, and no preference means no theme (light). |
| M2-THEME-03 | Unit | `project.json` `theme` is `system` when left out (and isn't written back) and then asks the system; `light` and `dark` are kept and force it without asking; an unknown value warns and means `system`. |
| M2-THEME-04 | Manual | On Linux (GNOME, KDE or Fluid), switching the desktop between light and dark restyles a running game's `prefers-color-scheme` rules in the main window and its secondary windows within a frame; `theme: "dark"` keeps it dark. |
| M2-BLEND-12 | Integration | GLES `set_linear_blur`: on sRGB canvases a `backdrop-filter: blur()` over a black/white edge averages in linear light (193 just inside the white, into sRGB and plain targets; 136 without it, as browsers), black and white stay so, and linear canvases give 193 too. |

### Box visuals (styles and draw commands, no GPU)
| ID | Kind | Checks |
|---|---|---|
| M2-VIS-01 | Unit | `hsl()/hsla()` and named colours parse (`rebeccapurple`, `hsl(120 100% 25%)`). |
| M2-VIS-02 | Unit | `border: "2px solid red"` sets all widths and the colour; `border: "none"` clears; unsupported styles (`dashed`) warn. |
| M2-VIS-03 | Unit | `borderRadius` 1–4 values map to the right corners; per-corner props; `"50%"` gives a circle on a square box. |
| M2-VIS-04 | Unit | `boxShadow` lists parse: `"0 4px 12px rgba(0,0,0,.4), inset 0 0 0 1px #fff"` → two shadows with the right fields; bad lists keep the old value. |
| M2-VIS-05 | Unit | `filter`/`backdropFilter` accept `blur(Npx)` and `none`; other functions warn. |
| M2-VIS-06 | Unit | Gradient and `url()` backgrounds parse; size/position/repeat keywords and lengths parse. |
| M2-VIS-07 | Unit | Draw order per node (CSS painting order; `filter` and opacity apply to the box's own shadows too): backdrop blur → push layer (if filter or group opacity) → outer shadows (last in the list first) → fill/border → inset shadows → children → pop layer. Layer bounds cover everything drawn inside plus 3× the blur. |
| M2-VIS-08 | Unit | With group opacity, a half-opaque parent emits one layer with opacity 0.5 instead of multiplying children's alpha. |

### Integration (React in QuickJS)
| ID | Kind | Checks |
|---|---|---|
| ~~M2-INT-01~~ | Integration | The `boxes` fixture bundle runs in `QuickJsRuntime`; applying its commits to `UiTree` gives the expected tree and layout rects. (removed 2026-10-28: QuickJS removed) |
| ~~M2-INT-02~~ | Integration | A `setTimeout`-driven state change produces only incremental ops (no recreation of unchanged nodes). (removed 2026-10-28: QuickJS removed) |
| M2-MAN-01 | Manual | `platypus-app examples/boxes`: resizing the window relayouts smoothly; the counter adds and removes boxes. |

### Performance
Benches: `cargo bench -p web_ui_dom` (layout) and `cargo bench -p platypus_script` (commits). The tree is an
editor-like UI of **2,246 nodes** (toolbar, a 600-row file tree, a grid of 150 cards with shadows, an
inspector of 40 fields), applied as one commit of 6,738 ops.

| ID | Kind | Initial target | Measured (2026-10-16, release, RTX 5080 desktop CPU) | Revised target |
|---|---|---|---|---|
| M2-BEN-01 | Benchmark | Full layout: < 2 ms | **3.46 ms** | < 5 ms (one-off at load) |
| M2-BEN-02 | Benchmark | Relayout after one leaf change: < 0.2 ms | **0.58 ms** | < 1 ms |
| M2-BEN-03 | Benchmark | Apply the whole tree's commit: < 1 ms | **3.10 ms** (was 5.1 ms; boxing nodes halved our share) | < 5 ms (one-off at load) |
| M2-BEN-04 | Benchmark | JS→Rust transfer of 1,000 ops: < 0.5 ms | **0.40 ms** (0.59 ms including building them in JS) | < 0.5 ms ✓ |
| — | Reference | Relayout after a window resize | 0.43 ms | — |
| — | Reference | Draw list for the whole tree | 0.19 ms | — |

**Where the time goes** (profiled with a timing layout-engine wrapper): about 85% of a relayout is Taffy
recomputing flex/grid for the changed node's ancestors (its pixel rounding is only ~0.1 ms); our own
bookkeeping is ~0.1 ms. Applying a commit is ~1.8 ms of Taffy node creation plus ~1.7 ms of ours (about
0.3 ms of that is style parsing).

**Decision: keep Taffy.** The initial targets were guesses made before measuring. The measured costs
fit comfortably in a frame: a worst-case incremental update of this 2,246-node UI (relayout + draw list)
is ~0.8 ms, about 5% of a 60 Hz frame, and full builds happen once at load. Yoga would do the same
ancestor relayout work, so a Yoga spike isn't justified now. Revisit at M5.e with the real editor UI
(virtualized lists will keep node counts down); the `M2-LAY-05` fixtures are ready if we do.

---

## M3 — Real UI: text, CSS, interaction

### M3a — Text and fonts
| ID | Kind | Checks |
|---|---|---|
| M3-TXT-01 | Golden | A text label renders crisply at 1× and 2×, including non-Latin text (CJK) and a colour emoji. |
| M3-TXT-02 | Unit | Text wraps to the container width; the measured height feeds back into layout (a `<text>` in a column pushes its siblings down). |
| M3-TXT-03 | Benchmark | Re-measuring unchanged text hits the cache (no shaping); changing one text node re-shapes only that node. |
| M3-TXT-04 | Golden | `color`, `fontSize`, `fontWeight: bold`, `fontStyle: italic`, `lineHeight`, `letterSpacing`, `textAlign`, `textDecoration`, `whiteSpace` render as expected. |
| M3-TXT-05 | Golden | `textShadow` with offset, blur and colour; multiple shadows stack in CSS order (first on top). |
| M3-TXT-06 | Unit | `color` and font properties inherit to descendants unless overridden; `currentColor` follows `color` (borders, shadows, gradients). |
| M3-TXT-07 | Unit / JS unit | React text children and nested `<span>`s produce text runs with the right styles; text updates send `SET_TEXT`; bare strings in `<box>` get an anonymous text wrapper. |
| M3-TXT-08 | Unit | Complex scripts segment with dictionaries: Ctrl+Shift+Right in `日本語の文章` selects `日本語`, and unspaced Thai wraps at word boundaries in a narrow box. |
| M3-TXT-09 | Unit / Integration / JS unit | Right-to-left text: `direction` parses and inherits; the `dir` attribute sets it unless CSS does (and `[dir]` selectors match); rtl blocks start at the right and `text-align: start/end` follow direction; mixed Latin/Hebrew runs order by the paragraph direction; rtl inputs and textareas align right (placeholder too) and arrow keys move visually; React sends `dir` as an attribute. |
| M3-TXT-10 | Unit + Integration + Golden | `text-transform` (capitalize across runs, `ß` → `SS`) and `text-overflow` (not inherited) parse; an ellipsis cuts lines only where overflow clips, keeps glyphs inside the box, ends with the `…` glyph, and goes on the left for rtl. |
| M3-TXT-11 | Integration | Long words break with `overflow-wrap: anywhere`, `word-wrap: break-word`, `word-break: break-word` and `break-all`; `pre-line` keeps newlines but collapses spaces, unlike `break-spaces`. |
| M3-TXT-12 | Unit + Integration | The `font` shorthand (resets left-out parts; bare numbers are weights), size keywords, named weights and `bolder`/`lighter`; `font-variant-numeric` and `font-feature-settings` become features, and `tabular-nums` gives digits one width. |
| M3-TXT-13 | Unit + Golden | The `text-decoration` shorthand (lines, style, colour, thickness; resets what it omits) and longhands parse; solid, double, dotted, dashed, wavy, overline and thick line-through decorations render. |
| M3-TXT-14 | Unit + Golden | `text-stroke` / `-webkit-text-stroke` and longhands parse and inherit; hollow outlined text and filled text with a stroke render. |
| M3-TXT-15 | Unit + Integration + Golden | `caret-color` and `font-smooth` / `-webkit-font-smoothing` parse and inherit; a field draws its caret in `caretColor` (or the text colour for `auto`); unsmoothed text has no partly covered pixels. |
| M3-FNT-01 | Integration | A font loaded with `loadFont` (and with `@font-face`) is used by `fontFamily`; text relayouts when it arrives; missing fonts fall back down the list, then to the bundled default; unsafe paths are rejected. |
| M3-FNT-02 | Unit | Picking weight/style from a family with several faces chooses the closest match (CSS font matching); a family with only an italic face uses it for normal text instead of falling back to another family. |

### M3b — CSS stylesheets and selectors
| ID | Kind | Checks |
|---|---|---|
| M3-CSS-01 | Unit | Stylesheets parse: rules, comments, `!important`, `@font-face`; unknown properties and at-rules warn without dropping the rest of the sheet. |
| M3-CSS-02 | Unit | Structural selectors match: `:first-child`, `:last-child`, `:only-child`, `:nth-child(2n+1)`, `:nth-child(odd of .x)`, `:nth-last-child`, `:first-of-type`, `:empty`, `:root`; combinators `>`, `+`, `~`, descendant. |
| M3-CSS-03 | Unit | Logical selectors: `:not(.a)`, `:is(.a, .b)`, `:where()` (zero specificity), `:has(> .child)`, `:has(+ .sibling)`. |
| M3-CSS-04 | Unit | Cascade: specificity, then source order; inline `style` beats rules; `!important` beats inline; inherited properties flow down. |
| M3-CSS-05 | Unit | Custom properties and `var(--x, fallback)`, including inheritance and fallbacks for undefined variables. |
| M3-CSS-06 | Unit + Golden | `::before`/`::after` with `content: ""` and `content: "text"` create first/last generated children with their own styles; removing the rule removes them; they're invisible to React. |
| M3-CSS-07 | Unit | Restyle after changes: adding a class, inserting a sibling (`:nth-child`, `+`), and a descendant change that affects a `:has()` ancestor all update the right nodes. |
| M3-CSS-08 | Unit | Simple selectors: type, `*`, `.class` (multiple classes), `#id`, `[data-x]`, `[data-x="y"]`, and compound forms like `box.card#main`, with correct specificity. |
| M3-CSS-09 | Unit | `:empty` matches no children and no text; `:blank` also matches whitespace-only text; neither matches a node with a child box. |
| M3-CSS-10 | Unit + Integration | `:hover`, `:active`, `:focus`, `:focus-visible`, `:focus-within`, `:enabled`, `:disabled`, `:checked` follow element state; toggling `disabled`/`checked` props restyles; disabled elements ignore pointer and focus. |
| M3-BEN-01 | Benchmark | Incremental restyle on the 2,246-node tree after one class change: **< 1 ms**; full style of the tree tracked. |

M3b restyle results (`cargo bench -p web_ui_dom --bench restyle`; 2,246 nodes, ~30-rule editor stylesheet
with combinators, `:nth-child`, `:has`, `:focus-within` and variables; times include the following
layout pass):

| Measurement | Naive (match every rule, invalidate generously) | Rule index + dependency-aware invalidation |
|---|---|---|
| Style the whole tree | 50 ms | **8.8 ms** |
| One class change mid-list (M3-BEN-01) | 2.2 ms | **0.20 ms** ✓ |
| Hover a card | 0.61 ms | **0.21 ms** |
| Focus an input (`:focus-within`) | 0.21 ms | **0.20 ms** |

### M3c — Interaction
| ID | Kind | Checks |
|---|---|---|
| M3-EVT-01 | Integration | A click hits the topmost node under the point, respecting rounded corners, `pointerEvents: none`, `display: none` and overflow clipping. |
| ~~M3-EVT-02~~ | Integration | Events capture down and bubble up the path; `stopPropagation()` stops them; `preventDefault()` is reported back. (removed 2026-10-28: QuickJS removed) |
| ~~M3-EVT-03~~ | Integration | `onClick` in a React component runs when its box is clicked; `:hover` / `:active` styles apply while the pointer is over / pressed. (removed 2026-10-28: QuickJS removed) |
| ~~M3-EVT-04~~ | Integration | Tab / Shift-Tab follow `tabIndex` and tree order; the focused node gets key events; `:focus`, `:focus-visible`, `:focus-within` apply. (removed 2026-10-28: QuickJS removed) |
| M3-EVT-06 | Integration + JS unit | Pointer capture needs a held button; while captured, moves and hover go to the capturer even over another element; the release goes to it and clicks it, then `lostpointercapture` and hover returns to what's under the pointer; capture ends on `releasePointerCapture`, removal and window blur; React sends the ops and `hasPointerCapture` follows the events. |
| M3-EVT-05 | Integration + Golden | `overflow: hidden` clips children (including rounded clips); `overflow: scroll` scrolls with the wheel and keeps hit testing consistent with what's drawn. |
| M3-EVT-07 | Integration | A span inside text is the target over its own characters (and in event paths, under its text); elsewhere, and over a `pointerEvents: none` span, the text element is hit. |
| M3-EVT-08 | Integration + JS unit | `scrollIntoView` puts an element at the start, centre or end of each scroll container, or (`nearest`) scrolls only as far as needed and not at all when it's visible, clamped to the scroll range; `ref.scrollIntoView()` takes the DOM's arguments and defaults (`block: "start"`, `inline: "nearest"`; `false` is the end). |
| M3-EVT-09 | Integration + JS unit | Smooth scrolling: `behavior: "smooth"` (or `auto` under `scroll-behavior: smooth`) on `scrollTo` / `scrollBy` / `scrollIntoView` eases in and out over 250 to 500 ms by distance, sends `scroll` events as it moves, stops when something scrolls it directly, and `scrollBy` steps add up from where it is heading; refs take the DOM's option objects (`{ left, top, behavior }`). |
| M3-EVT-10 | Integration | `scroll-padding` (1 to 4 lengths, the side longhands, `block` / `inline`) insets the view `scrollIntoView` aligns to, so an element lands clear of a header or fade at the container's edges. |
| M3-EVT-11 | Integration | Events with no element target (web-ui `web_ui_dom` `tests/document_events.rs`): with `Interaction::set_document_events(true)` keys while nothing has focus, presses, releases, clicks (press and release over nothing), moves and wheel turns over no element arrive with an empty path, over an element with its path as before, mouse back / forward (buttons 3 and 4) both ways with no click; `Input::WindowBlur` / `WindowFocus` / `WindowResize` give `blur` / `focus` / `resize` (the size in `x` / `y`); a prevented `keydown` keeps Tab from moving focus; with it off (the default) none of these is sent. |
| M3-EVT-12 | Integration | `window` / `document` listeners in `web_ui_react` (`tests/reconcile.rs`): capture listeners of `window` then `document` run before the tree's handlers, `document`'s then `window`'s bubble listeners after; a stopped event (an element's or a listener's `stopPropagation`) skips the later stages while the stage's other listeners run; `preventDefault` from a window listener is returned; a duplicate add (same type, function, capture) is ignored; `once` runs once; `removeEventListener` by function; `mousedown` / `mouseup` / `mousemove` hear the pointer events under their own type; a non-bubbling event reaches only capture listeners; an event with no element and the window's `focus` / `blur` / `resize` reach only the listeners; a runtime that is not the main window's hears none. |
| M3-EVT-13 | Integration | `UiTree::client_rect` is `getBoundingClientRect` (web-ui `web_ui_dom` `tests/document_events.rs`): a box 150 down a scroller scrolled 100, with `translate(7px, 3px) scale(2)`, has its transformed bounds at the right window position, the scroller and the column keep theirs, a rotated ancestor carries its children, a `display: none` or unknown node has none; `metrics::metric` gives `offsetWidth` (untransformed), `clientHeight`, `scrollHeight`, `scrollTop` and the rect's four numbers, 0 for an unknown node. |
| M3-EVT-14 | Integration | A compiled program's `window.addEventListener("keydown", f)` through `web_ui::Program` (web-ui `src/program/dom_tests.rs`): it hears a key with nothing focused; capture listeners run before the element's `onKeyDown`, `document` and `window` listeners after; an element's `stopPropagation` keeps the event from them; a window listener's `preventDefault` keeps Tab from focusing the box; `{ once: true }` runs once; `removeEventListener` removes by function; `blur`, `focus` and `resize` arrive; a back-button press over nothing reaches a `mousedown` listener with `button` 3; `fullscreenchange` reaches `document.addEventListener`. |
| M3-EVT-15 | Integration | A compiled program's `ref.current.getBoundingClientRect()`, `offsetWidth`, `clientHeight`, `scrollHeight`, `scrollTop` (through `web_ui::Program`, `src/program/dom_tests.rs`): a box 150 down a 300 tall column inside a 100 tall scroller scrolled 100 and translated by (50, 5) reads `60,75,40,20` (`right` 100, `bottom` 95), scrolled to the top `60,175,40,20`. |
| M3-EVT-16 | Unit | The generated declarations (web-ui `web_ui_cli` `types.rs`) have `window.addEventListener<K extends keyof WindowEventMap>` and `removeEventListener`, `document` as one namespace with both these and the Fullscreen API's members, `WindowEventMap`, `AddEventListenerOptions`, `DOMRect`, and on `PlatypusElement` `getBoundingClientRect()`, `offsetWidth` ... `scrollLeft`, none of the hidden natives. |
| M3-IME-01 | Integration | IME composition (pre-edit) text shows in a text field and the committed text is inserted; the candidate window is positioned at the caret. |
| M3-BG-01 | Unit + Golden | `conic-gradient` (start angle, centre, angle/percentage stops, two-position stops) and the `repeating-` gradients parse, and render as a pie, repeating stripes and a rotated off-centre conic. |
| M3-BG-02 | Unit + Golden | Background layer lists (images, clips, repeats, positions, `position-x/-y`) parse; `round`/`space` fit whole tiles; a content-box-clipped colour, two clipped layers, spaced tiles and gradient text (`background-clip: text`) render. |
| M3-BG-03 | Unit + Golden | Blend modes parse; `mixBlendMode` multiply, screen, difference and color give the W3C results over a backdrop; `backgroundBlendMode` multiplies a layer into the colour without touching what's beneath the element. |
| M3-BG-04 | Golden | Gradients follow `background-size`, `-position` and `-repeat`: a repeated 20px tile makes stripes; a single no-repeat tile sits at the right. |
| M3-BG-05 | Unit + Golden | `radial-gradient(circle at X Y, ...)` parses its centre (a colour before `at` is rejected); a radial centred on the top-right corner is sized to the far corner on both executors; a pixel-stop ring paints inside an overflow-hidden parent. |
| M3-BRD-01 | Unit + Golden | Border styles and per-side colours parse (shorthands, longhands, 1-4 values; `none` sides take no space); side colours join on the diagonals, and dashed, dotted, double, inset and a single dashed side render. |
| M3-BRD-02 | Unit + Integration + Golden | Elliptical radii parse (`a / b`, per-corner pairs) and resolve like CSS (`50%` of a wide box is an ellipse); hit testing follows the ellipse; ellipses and shallow corners with a border render. |
| M3-BRD-03 | Unit + Golden | Outline properties parse (shorthand defaults, `auto`, negative offsets; `hidden` rejected); a solid outline sits outside the box past its offset, and a dashed one follows rounded corners. |
| M3-BRD-04 | Unit + Golden | `border-image` shorthand and longhands parse; the nine pieces map slices to the border (fill, round tiles, scaled-down widths, outset); tiling along an axis; an image 9-slice, a gradient border and a filled one render. |
| M3-CLIP-01 | Unit + Integration + Golden | SVG path data flattens (relative commands, curves, arcs, flags without separators; malformed data rejected); `polygon()` and `path()` clips resolve against the reference box and hit testing follows them (evenodd holes); a triangle, a framed hole and a clipped opacity group render. |
| M3-CLIP-02 | Integration | Drawing: an absolute dropdown whose containing block is outside a static `overflow: hidden` bar is drawn without the bar's clip (its siblings before and after keep it); a clipping containing block, a positioned bar, a transformed bar and the root behave as CSS says; a `clip-path` between still clips it, an opacity group outside the bar still holds it, one inside the bar keeps the clip (a known limit). |
| M3-CLIP-03 | Integration | Hit testing matches: the dropdown is hit below the bar and over it, a positioned bar's dropdown is not hit outside the bar, and the bar's clipped-off siblings stay unhittable. |
| M3-CLIP-04 | Integration | Scrolling: a dropdown in a static scroller doesn't move when it scrolls, its `scroll_path` skips the scroller, and the wheel over it doesn't scroll the scroller (over the scroller's own content it does). |
| M3-FX-01 | Unit | `opacity` accepts numbers, numeric strings and percentages. |
| M3-FX-02 | Unit + Golden | Filter chains parse (amount defaults and limits, blurs combine, colour functions compose in order, bad functions rejected; no `drop-shadow` in `backdrop-filter`); grayscale, brightness, invert, hue-rotate, sepia, a shape-following drop shadow and a greying backdrop filter render. |
| M3-FX-03 | Unit + Golden | `image-rendering` parses and inherits; a scaled-up image blends between texels by default and keeps them pure when `pixelated`. |
| M3-FX-04 | Unit + Golden | Mask lists and modes parse; alpha and luminance gradient masks fade a box; a repeated dot mask cuts out the box and its child. |
| M3-FX-05 | Pixel | A spread box shadow and a negative-offset shadow as large as half their box paint inside an `overflow: hidden` parent. |
| M3-XF-01 | Unit | Every 2D and 3D transform function maps points like CSS (rotation direction, order, origin, `matrix`/`matrix3d` layouts, perspective scaling); homographies invert; back faces are detected; the individual properties and `transform-origin` parse; bad functions are rejected. |
| M3-XF-02 | Integration + Golden | Hit testing follows rotation, 3D turns and `backface-visibility`; `preserve-3d` combines turns before flattening; transform properties accept every form and keyword; a rotated bordered box with text, a skewed gradient, a card in perspective with a clipped child, and scaled text render. |
| M3-XF-03 | Unit + Golden | Text under a transform that only scales evenly and moves (`Homography::as_scale_translate`) is rasterized at its on-screen size in window space, so it stays sharp while it pops in or is scaled (golden `M3-XF-02`); rotated, skewed, unevenly scaled or perspective text keeps sampling its masks in the plane. |
| M3-VIS-01 | Integration | `visibility: hidden` keeps layout space, draws nothing and takes no hits (the element behind is hit); a `visible` child still draws and is hit; a visible span in hidden text draws only its own glyphs. |
| M3-LST-01 | Integration + Golden | List items get markers numbered by position (renumbered after removals); every marker type, strings and `none`; outside markers hang in the padding while inside ones take space; `::marker` rules style markers; discs, numbers, inside roman numerals, string markers on text items and image markers render. |
| M3-SEL-01 | Integration | Static text: dragging selects and Ctrl+C copies; a click collapses; double-click selects a word and triple-click a line; `user-select: none` blocks it (and shows the arrow cursor), `all` takes the whole block, a child can opt back in with `text`; presses map through transforms. |
| M3-SEL-02 | Integration | Selected text draws a highlight (default blue); an ancestor's `::selection` sets its background and recolours the selected glyphs; `::placeholder` sets a field placeholder's colour, opacity and font size. |
| M3-CUR-01 | Unit + Integration | `cursor` image lists parse (keyword last, two-number hotspots) and inherit; bad lists are rejected; disabled fields show `not-allowed`; PNG cursors take the CSS hotspot and scale with the window, `.cur` files bring their own hotspot, oversized or broken images are skipped; every CSS keyword maps to an OS cursor. |
| M3-DLG-01 | Integration + JS unit | Closed dialogs are hidden and keep their authored `display`; open ones centre; modal ones paint and hit above fixed `zIndex` elements over a window-sized `::backdrop` (default tint, `::backdrop` rules); a modal takes focus, traps Tab and gives focus back; Escape and (with `closedBy="any"`) backdrop clicks send `cancel` then `close`, a prevented `cancel` stops `close`, `none` ignores both; `[open]`/`[modal]` selectors; React sends the attributes and runs non-bubbling `onCancel`/`onClose`. |
| M3-DLG-02 | Golden | A modal dialog over a darkened, blurred `::backdrop` on a striped page. |
| M3-DLG-03 | Integration | A script that focuses a field inside a modal as it opens keeps that focus, and closing the dialog gives focus back to what had it before; `UiTree::to_window` maps a point through the dialog's centring translate to where it is hit (`to_local` undoes it) (`crates/web_ui_dom/tests/dialog.rs`). |
| M3-ANI-01 | Unit | Timing functions (`ease` mid-point, `cubic-bezier` limits, every `steps()` position); values interpolate token by token (lengths, numbers, colours premultiplied, mixed units through `calc()`, transforms with matching functions, `none` as the neutral form); non-matching values don't; the `transition` shorthand and property matching. |
| M3-ANI-02 | Integration + JS unit | Hover rules and inline styles (without stylesheets) transition over time with delays and easing; a reversal starts from the current value; unlisted properties snap and removing `transition` ends it; `transitionrun`/`start`/`end`/`cancel` events reach scripts with the property and elapsed seconds, and `onTransitionEnd` bubbles in React. |
| M3-ANI-03 | Unit + Integration + JS unit | `@keyframes` parse (offsets sorted, selector lists, bad blocks dropped, `!important` ignored); the `animation` shorthand; sampling by phase, direction, fill mode and pause; keyframes with implicit ends and discrete flips; stylesheet and inline animations run, iterate, fill, pause and resume, end and report events; infinite alternating animations keep running; `onAnimationEnd` gets the name. |
| M3-ANI-04 | Integration | New elements transition from `@starting-style`; elements already styled ignore it when a class adds one; opening a dialog runs its starting style. |
| M3-ANI-05 | Integration | With `:outro` rules a removed element stays, fading out, unhittable and unfocusable, until its transition ends; without `:outro` rules (or with nothing to animate) removal is immediate; an exit animation holds removal but an ongoing infinite one doesn't. |
| M3-SEL-03 | Golden | A focused field's selected text (default highlight), static text dragged across under an ancestor's `::selection` (yellow, recoloured glyphs), and a field's styled `::placeholder`. |
| M3-ANI-06 | Golden | One keyframe animation (colour, rotation, radius) sampled at 0/25/50/75/100% through negative delays, and a width + colour transition caught halfway. |
| M3-SCR-01 | Integration | `scrollbar-gutter: stable` narrows a clipping box's content by the scrollbar and its margins (less for `thin`, nothing for `visible`); `overscroll-behavior: contain` stops a wheel at an inner scroller's end from scrolling the outer one. |
| M3-GAME-01 | Golden | Image tints: an untinted grayscale tile, red and half-transparent blue tints, a green-tinted border image and a yellow-tinted `image` element. |
| M3-GAME-02 | Unit | UI scale modes (none, fixed, target height, fit a design) give the right factor, clamped and safe for a minimised window; `UiScale.none/fixed/height/fit` set the mode the host reads and a zero, negative or NaN size leaves it as it was (`platypus_engine_api::ui_scale`; re-added natively 2026-10-28 after the QuickJS `setUiScale` went). |
| M3-CSS-11 | Unit + Integration | Nested rules flatten against their parent (`&`, implicit descendant, `>`, compound `&.x`, ident-first `text:first-child`, selector lists via `:is()`), declarations after nested rules still belong to the parent, bad nested rules and nested at-rules warn; nested `:hover` rules restyle children. |
| M3-CSS-12 | Integration | `@import` loads files relative to the importing sheet (nested imports relative to theirs), applies them before the importer's rules, rebases their `url()`s, and warns about missing files, cycles and conditional imports. |
| M3-CSS-13 | Unit | Minified function lists get a space between calls (`translateY(0)scale(1)` → `translateY(0) scale(1)`, also before `#` colours); strings and custom properties are kept as written. |
| M3-CSS-15 | Integration | `content` strings decode CSS escapes: `\201C` (hex, with its closing space), escaped quotes, `\` + newline continuations (the css example's curly quote). |
| M3-CSS-14 | Integration | Setting text on an empty text node (and emptying it again) re-evaluates `:empty` on its parent and `:has(span:not(:empty))` above it. |
| M3-CSS-15 | Integration | `content` strings decode CSS escapes: `\201C` (hex, with its closing space), escaped quotes, `\` + newline continuations (the css example's curly quote). |
| M3-SVG-01 | Golden | An SVG file (gradient, dashed stroke, path, text) as a 32px background and a 96px `image` rasterized sharp at that size, and a tiled `data:image/svg+xml` background. |
| M3-SVG-02 | Unit + Integration | Attribute names (camelCase kept, kebab otherwise), natural sizes from width/height/viewBox, escaping, CSS transforms in SVG syntax; an `svg` sizes from its attributes, serializes its content with attributes, CSS presentation properties and `currentColor`, restyles on `:hover` and transitions `fill`; its content isn't laid out, it's hit as one box, its `text` isn't a Platypus text block, and attribute/CSS size changes resize it. |
| M3-SVG-03 | Golden | Inline SVG at 2x: a gradient from `defs` clipped by a `clipPath`, a dashed `currentColor` ring, a CSS-rotated polygon and SVG text, all styled from a stylesheet. |
| M3-SVG-04 | Integration | An `svg` whose opacity transitions on a parent's `:hover` fades in and out through its box's layer only (not also through an `opacity` in its markup), and isn't drawn at opacity 0. |
| M3-FNT-03 | Unit + Integration | WOFF and WOFF2 subsets of Inter register under a family name and decode to plain TrueType data; truncated files are rejected; `@font-face` `src` lists pick the first usable format, skipping `local()`, EOT and SVG fonts. |
| M3-MQ-01 | Unit | Media queries: min/max and range syntax, em units, media types with `not`/`only`, comma lists, nested `and`/`or`/`not`, aspect ratios, resolution in dppx/dpi, colour scheme, pointer/hover, reduced motion; unknown features don't match and malformed queries are rejected. |
| M3-MQ-02 | Integration | `@media` rules (top level and nested in a rule) apply and stop applying as the window resizes and the colour scheme changes; `print` never applies; `@import ... (min-width)` imports apply only when the query matches, and `supports()` imports are skipped. |
| M3-IMG-02 | Unit | With decoding off the thread (`image_cache::set_async`, on in `web_ui` windows except screenshot runs), a raster image has no size and no upload at first and `decoding(url)` is true; once a worker finishes it is uploaded with its size; a broken `data:` URL fails once, as a synchronous load would. |
| M3-IMG-03 | Unit | An `http(s):` image source is read through `web_ui_core::set_remote_reader` (registered by `web_api_net`: `fetch`'s client and policy) on a decode worker, never the drawing thread, then uploaded with its size. |
| M3-IMG-01 | Integration / JS unit | `image` elements: `Image` sends `src` as an attribute; the tree requests each `src` once, takes the natural size the app reports (one known axis keeps the ratio; failed loads stay empty), and draws the image in the content box per `objectFit` / `objectPosition`, clipped. |
| ~~M3-INP-01~~ | Integration | A controlled `<input>`: typing calls `onChange`, the value round-trips, selection with mouse and Shift+arrows works, copy/paste uses the clipboard. (removed 2026-10-28: QuickJS removed) |
| M3-INP-03 | Integration | `<input type="password">`: five `i`s and five `W`s draw alike (one bullet each) while `editor_value` and `input` events carry the typed text; edits (Backspace, Delete, typing at the caret, over a selection, paste, a typed bullet, multi-byte characters) land where the caret is; Ctrl+Arrow/Backspace/Delete go to the ends; copy and cut give nothing and cut deletes nothing; `value` and `type` changes keep the text. |
| M3-INP-04 | Integration | `type="number"` drops letters (except `e`) from typed and pasted text and ArrowUp/ArrowDown step by `step` from `min`, stopping at `min`/`max` without float noise and snapping to the grid; `type="search"` clears on Escape; `maxLength` cuts typing and paste (a selection makes room, a password counts characters); `email` is plain text. |
| M3-INP-05 | Integration | Constraint validation of text fields: `required` is missing only when empty; `email` and `url` need their shape; `pattern` must match the whole text (a bad pattern is ignored, a textarea has none) and `minLength` counts characters; `number` checks `min`, `max`, the `step` grid from `min` (`any` lifts it) and bad input; `:valid` / `:invalid` / `:required` / `:optional` restyle as the user types and when `pattern` changes, and a disabled field is never invalid. |
| M3-INP-02 | Integration | Text-field shortcuts (Ctrl/Cmd+A/C/X/V) follow the physical key `code` when the layout's `key` isn't a Latin letter (Russian layout: `key` "ф", `code` "KeyA" selects all); AltGr (Ctrl+Alt) still types. |
| M3-PAD-01 | Integration | Gamepad button events from `gilrs` reach scripts (using a simulated device where possible). |
| M3-PAD-02 | Unit | Each pad connection reaches scripts once: pads already plugged in are announced on the first poll, a repeated `Connected` for a known pad is dropped, and one that disconnects and comes back is announced again. |
| M3-MAN-01 | Manual | `platypus-app examples/form` on Windows: hover/active styles, typing with a Japanese or Chinese IME, scrolling a long list. |

### M3d — Floats and tables

| ID | Kind | What |
|---|---|---|
| M3-FLT-01 | Integration | A text block beside a left float starts its lines after the float while they touch it, and returns to the edge below it; its box keeps the full width. |
| M3-FLT-02 | Integration | A right float sits at the right edge and the lines end before it. |
| M3-FLT-03 | Integration | Floats on both sides leave the middle for the lines. |
| M3-FLT-04 | Integration | Floats of one side sit next to each other, then wrap below the first. |
| M3-FLT-05 | Integration | `clear` moves a block below the floats; a block without it keeps its place. |
| M3-FLT-06 | Integration | A float sticks out of a plain block; a `flow-root` (and a formatting context root) contains it. |
| M3-FLT-07 | Integration | A word wider than the room beside a float moves the line below the float. |
| M3-FLT-08 | Integration | `text-align` aligns each line within the room beside a float. |
| M3-FLT-09 | Integration | `float` is ignored on flex and grid items. |
| M3-FLT-10 | Integration | Removing, changing or resizing a float relayouts the text beside it (no stale cache). |
| M3-FLT-11 | Integration | A float's margins keep text away from it. |
| M3-FLT-12 | Integration | Text with padding and a background wraps around a float inside its padding box. |
| M3-FLT-13 | Integration | An `image` floated in a block of bare text: the paragraph wraps around it. |
| M3-FLT-14 | Integration | A later paragraph stays clear of an auto-height float's bottom margin. |
| M3-FLT-15 | Integration | The taller of two floats keeps narrowing lines after the shorter one ends (needs taffy 0.15.1: 0.15.0 lost the tail of the taller float). |
| M3-TBL-01 | Golden | The table of `examples/table`: content-sized columns, header, striping, a wrapping note, right-aligned numbers, a column-span footer. |
| M3-TBL-02 | Integration | In a grid of `display: contents` rows the columns line up across rows and are sized from every row's content; the `1fr` column takes the rest. |
| M3-TBL-03 | Integration | A long cell wraps and every cell of its row grows to the row's height. |
| M3-TBL-04 | Integration | `text-align: right` aligns numbers to the cell's edge. |
| M3-TBL-05 | Integration | `grid-column` / `grid-row` spans act as colspan and rowspan and following rows' cells skip the spanned column. |
| M3-TBL-06 | Integration | A `display: contents` row is hovered through its cells, and `.row:hover .cell` styles only that row's cells. |
| M3-FLT-20 | Golden | A page with a left picture, a right pull-quote, a paragraph flowing between and under them, and a `clear: both` bar. |

---

## M4 — Hot reload

| ID | Kind | Checks |
|---|---|---|
| M4-HOT-01 | Integration | Changing a component's `onUpdate` and reloading runs the new code on the next tick. |
| ~~M4-HOT-02~~ | Integration | `@property` values and script components' plain fields survive a reload (`speed` set to 42 is still 42, a counter keeps counting), references between objects are remapped, `onStart` doesn't run again and `onReload` does, and the clock carries on. (removed 2026-10-28: QuickJS removed) |
| ~~M4-HOT-03~~ | Integration | Objects, hierarchy and transforms come back where they were after a script reload (rebuilt from the saved scenes). (removed 2026-10-28: QuickJS removed) |
| M4-HOT-04 | Integration | A reload with a syntax error (or a throwing top level) keeps the old code running and reports the error. |
| ~~M4-HOT-05~~ | Integration | A renamed or removed property is dropped with a warning; new properties get their defaults; a saved class that isn't registered any more makes the reload start over. (removed 2026-10-28: QuickJS removed) |
| M4-HOT-06 | Integration | A dev build reloaded in place: a React counter keeps its count while rendering with the new code (Fast Refresh), a live component answers with its new class and keeps its fields, and the top level's style sheet is swapped, not added twice. |
| ~~M4-HOT-07~~ | Benchmark | Reload of a ~1 MB bundle with 1,000 components (each with a child object), keeping their state: **< 100 ms** (`crates/platypus_scene/benches/reload.rs`; ~146 ms on 2026-10-17, not met yet). (removed 2026-10-28: QuickJS removed) |
| M4-HOT-08 | Manual | Edit a TS file while the game runs; the change appears without restarting. |
| M4-HOT-09 | Integration | Clearing the UI tree for a reload removes every script node (attached or not, skipping `:outro`), and the new bundle's reconciler can reuse IDs from 1. |
| M4-HOT-10 | Integration | The bundle watcher reports a change to `game.js` once, after it settles; other files in the folder are ignored. |
| M4-HOT-11 | Unit | A texture made with `Texture.create` (point filtered, clamped, no mipmaps) is saved by `__platypus_save_state` and restored with its pixels and options, re-sent to the engine as before, and the restored material uses it. |

---

## M5 — Scene, assets and rendering

| ID | Kind | Checks |
|---|---|---|
| M5-OBJ-01 | Unit | GameObjects nest; walking is depth-first in order; parenting under itself is refused; destroying takes the subtree (parent first) and stale ids miss after their slot is reused. |
| M5-OBJ-02 | Unit | World transforms compose through the hierarchy (rotation and scale), cached or not; re-parenting can keep the world position; setting a world position under a rotated parent lands there. |
| M5-OBJ-03 | Unit | Moved objects (with their children) are reported once; unchanged sets aren't moves; a disabled parent deactivates its subtree. |
| M5-OBJ-04 | JS unit | GameObjects: creating and parenting send ops and mirror the hierarchy; re-parenting keeps the world position; world transforms compose through parents (`position`, `forward`, `lookAt`, `eulerAngles`, `inverseTransformPoint`); engine moves update the mirror without echoing ops. |
| M5-OBJ-05 | JS unit | Components: `addComponent` with props, `getComponent`, `findObjectOfType`, removal; engine-spawned components get the engine's object. |
| ~~M5-OBJ-06~~ | Integration | In QuickJS, a component creates a turret with a child and a `Spinner`; the spinner turns it 45° in 30 ticks (the child swings with it in Rust's scene), stops when the turret is disabled, and gets `onDestroy` when it's destroyed with its children. (removed 2026-10-28: QuickJS removed) |
| ~~M5-OBJ-07~~ | Integration | `scene.*` ops: bad ops fail; script changes aren't echoed back but engine moves are, as local transforms; destroying reports the subtree; ids past 2^24 stay exact. (removed 2026-10-28: QuickJS removed) |
| M5-MTH-01 | JS unit | `Vector3` / `Vector2` / `Vector2Int` / `Mathf` behave like Unity's (magnitude, normalized, angle, reflect, projectOnPlane, moveTowards, signedAngle, deltaAngle, ...) and are immutable. |
| M5-MTH-02 | JS unit | `Quaternion`: Euler degrees in Unity's order round-trip; `lookRotation`, `fromToRotation` (also opposite vectors), `slerp`, `rotateTowards`; Unity's statics `Quaternion.slerp` / `slerpUnclamped` / `lerp` / `lerpUnclamped` / `rotateTowards` / `dot` (clamped, the short way round). |
| M5-MTH-03 | JS unit | `Plane` / `Ray` / `Bounds` / `Rect` queries; `Pose` and `Vector4`; `Color.hex` (sRGB to linear and back) / `lerp`; `Mathf` extras (angles, `smoothDamp`, Perlin noise, powers of two, gamma). |
| M5-TIM-01 | JS unit | `TimeSpan`: parts, totals, C# constant and custom formats, parsing, millisecond rounding. |
| M5-TIM-02 | JS unit | `DateTime`: months 1-12, calendar arithmetic with month-end clamping, C# standard and custom formats, JS `Date` conversion, ISO parsing, UTC/local views. |
| M5-HLP-01 | JS unit | `Debug` / `Log` / `Console` reach the right console level and format vectors, objects, maps and cycles. |
| M5-HLP-02 | JS unit | `Time` advances per tick and `timeScale` scales the `dt` components get; `TimeSince`, `TimeUntil`, `Task.frame`. |
| M5-HLP-03 | JS unit | Seeded `Rng` / `Random` repeat and stay in range (ints, floats, unit circle/sphere, rotations, shuffle). |
| M5-HLP-04 | JS unit | Unity-style input: `getKeyDown`/`getKeyUp` last one tick (repeats aren't presses); `getAxis` combines keys and sticks; `getButton`. |
| M5-RND-05 | Golden | The world pass: a floor in perspective, a green plane seen through a half-transparent blue one, a textured plane, and a translucent screen-UI bar blended over the 3D view. |
| M5-RND-06 | Golden | Cameras draw into their viewports in depth order: a perspective view on the left, an orthographic top-down view on the right (a floor marker to the east appears right of centre), and a picture-in-picture inset over the left view. |
| M5-CAM-01 | JS unit | `Matrix4x4` (TRS, inverse, determinant); camera conversions for perspective and orthographic cameras with a `rect` (screen and viewport points round-trip, parallel orthographic rays); `Camera.main` / `allCameras` order; `CameraFollow` and `CameraOrbit`. |
| ~~M5-OBJ-08~~ | Integration | Lifecycle hooks run in Unity's order: start, fixed updates, update, late update, pre-render, destroy. (removed 2026-10-28: QuickJS removed) |
| M5-OBJ-09 | Unit | `Scene::tree_version` changes for renames, new children, children moved away and objects destroyed below an object, not for moves, flags, an unchanged name or edits in another tree. |
| M5-OBJ-11 | Unit | `Scene::moved_since`: after `update_world` nothing has moved; a move stamps the object and everything below it (not its parents or other trees) until the next update; a parent's move reaches children moved earlier in the epoch; stale objects, re-parented ones and destroyed ones count as moved. |
| M5-OBJ-10 | Unit | `mark_moved` stops at objects already stale and listed: over 3000 random moves, re-parentings, creations, destructions, `update_world`s and `take_moved`s in 40-deep hierarchies the moved list equals the old walk-the-whole-subtree one, in order, and every world matrix equals one composed from the locals. |
| M5-PNL-01 | JS unit | Each React root (screen or world panel) commits to its own engine tree with its target id; updates to a panel's nodes only go to the panel's tree; one root per target. |
| M5-PNL-02 | Unit | Rays meet panel quads at the right UV and distance (centre, corner); rays behind or parallel miss. |
| M5-PNL-03 | Manual | In `examples/world`, hovering the world panel's menu items highlights them, clicking counts, and the screen HUD still takes clicks over the panel. |
| ~~M5-RB-01~~ | Integration | In QuickJS with the app's physics sync: a crate with a `Rigidbody` and `BoxCollider` falls through a trigger and lands on a static floor (its GameObject at rest 0.5 m up; `onTriggerEnter` then `onCollisionEnter`); a kinematic body follows its script-moved GameObject. (removed 2026-10-28: QuickJS removed) |
| M5-RB-02 | JS unit | Colliders make a static body at the object (scaled sizes, materials); a `Rigidbody` makes it dynamic with mass and constraints; colliders share the body; `ForceMode` impulses; Unity's capsule height; contacts reach `onCollisionEnter/Exit` and `onTriggerEnter` on both objects. |
| M5-MSH-01 | Unit | Built-in primitives are valid, have unit normals, wind outwards (positive volume) and have Unity's sizes; missing normals are made from triangles. |
| M5-ANI-01 | JS unit | `AnimationCurve`: linear and eased segments, steps (infinite tangents), loop / ping-pong wrapping, smooth keys through their points, sorted keys, saving with steps kept. |
| M5-ANI-02 | JS unit | `AnimationClip`: curves by path pose descendants' transforms (one op each) and component properties, including a field of a value (`color.g`); missing paths are skipped; JSON round trip; events call methods on the object's components once per pass, looping too. |
| M5-ANI-03 | JS unit | `Animation`: play, crossFade weights (halfway is an even blend), clips played once hold their end and stop, inactive objects don't animate. |
| M5-ANI-04 | JS unit | `Animator`: a 1D blend tree mixes by its parameter; triggers start transitions and are used up; exit-time and Any State transitions (no re-entry), cross-fades; rotations blend the short way; `play` / `crossFade`; controllers save as JSON and in scenes. |
| M5-ANI-05 | Integration | `__platypus_animate(dt)` runs each frame after every `onUpdate`. |
| M5-ANI-07 | Unit | Native (`platypus_animation`): an `Animator` state keeps normalized time, so a blend tree whose clips differ in length keeps its phase when its parameter moves to the longer clip, then advances at the blend's pace (`animator.rs`). |
| M5-ANI-08 | Unit | Native (`platypus_animation`): bindings resolved once per (clip, root) give the same transforms, `active` flags, component writes and moved lists, bit for bit, as the string-keyed `Pose` they replaced (kept as a test oracle, `legacy_pose.rs`), over 300 random hierarchies, clips (duplicate, invalid and missing curves, curves sharing key times so they share the key search, other wrap modes), weights and times with renames, re-parenting, new children and destroyed objects between frames, one reused `Pose` throughout; a rename or a curve edit after binding is seen, and the kept clip length follows edits and curves added later (`pose_tests.rs`). |
| M5-ANI-09 | Unit | `Animator.cullingMode = cullUpdateTransforms`, unseen: no transform is written, but the clock advances and clip events fire; seen again, the pose is where it would have been (`culling.rs`). |
| M5-ANI-10 | Unit | `cullCompletely`, unseen: nothing runs, no events, the clock stops and the last pose holds; seen again it resumes from where it stopped. |
| M5-ANI-11 | Unit | A `cullUpdateTransforms` animator unseen for 25 frames of varying length gives, on every seen frame, exactly the transforms of an always-animated twin. |
| M5-ANI-12 | Unit | By default (`alwaysAnimate`) visibility is never asked and animation goes on unseen; `Animation.cullingType = basedOnRenderers` pauses its states' times while unseen; the components' `cullingMode` / `cullingType` properties set and read back, and `culledRoots` lists their objects. |
| M5-ANI-13 | Unit | The app's watch (`anim_cull.rs`): a culled object is seen through any renderer on it or below it, from the last frame's report; a renderer not watched before counts as seen; an object with no renderers is always seen; with no culled objects nothing is watched. |
| M5-ANI-17 | Unit | Animators posed in parallel (`parallel.rs`, 2, 3 and 8 threads) give every object's local transform bit for bit and the same events in the same order as the update in turn, over 90 frames of 64 figures with blend trees, triggered transitions, every culling mode, a legacy `Animation` among them and a moving parent; with one figure on another's arm (nested) too (that frame runs in turn); a clip animating `GameObject.active` keeps the update in turn. |
| M5-ANI-16 | Unit | Scene files (`platypus_scenes` kinds): an `Animator`'s controller, speed, `cullingMode` and `enabled` and an `Animation`'s clip, clips, `playAutomatically` and `cullingType` survive save then load (controller and clips made again from the file's shared `assets`), a prefab and `instantiate` (the live controller and clips kept); a file without these fields loads with the defaults and no warnings. |
| M5-ANI-15 | Unit | `Animator.update(dt)` poses a culled (`cullCompletely`, unseen) animator at once and keeps its events; with `enabled = false` the frame's update leaves it alone (pose held) while `update` still advances it; enabled and updated by hand it advances twice. |
| M5-ANI-14 | Unit | The culling safeguard (`anim_cull.rs`): an animated object with a physics component, `AudioSource`, `ParticleSystem`, `Light` or script component strictly below it is always seen and its renderers are not watched, with one warning (naming the object and component) per object; a component on the animated object itself does not block; the answer is worked out again only when a component is added or removed (`platypus_kinds::components_version`) or the culled objects' tree versions change; the blockers come from the physics, render, audio and script registries, and adding or removing counts. |
| M5-ANI-06 | JS unit | An `Animator` state keeps normalized time (Unity's): a blend tree whose clips differ in length keeps its phase when its weights change (a walk breaking into a run carries on mid-stride), then advances at the blend's pace. |
| M5-SKN-01 | Unit | A skinned glTF (`worm.glb`, made by `make_worm.py`) gives joints and normalized weights per vertex, its skin's joints and inverse bind matrices, and its animation's channels (rotation keys, a step channel). |
| M5-SKN-02 | JS unit | Skinned model parts get a `SkinnedMeshRenderer` with their bones (ids and bind poses in the op); the file's animations become clips with paths from the copy's root and play on their own; script meshes send bone weights (normalized) and bind poses. |
| M5-SKN-04 | Unit | Native (`platypus_animation::gltf`): a glTF animation's channels become a looping clip; rotation keys that switch sides are flipped to agree (cubic keys with their tangents), so sampling halfway between `q` and `-q` keeps the turn. `Model.animations` / a copy's `Animation` are built from them (`platypus_render_api` `models.rs`). |
| M5-SKN-03 | JS unit | glTF rotation keys that switch sides (q, then -q: the same turn) are flipped to agree when made into curves, so sampling between them keeps the turn (it summed to near zero and normalized to a wild pose: a leg flung up for a frame); cubic keys flip with their tangents. |
| M5-SKN-05 | Unit | Skinned renderers on one skeleton (the same bones and bind poses: a figure's body and joints) share one run of bone matrices in the views (`world_view.rs`); the same bones with other bind poses get their own. |
| M5-RND-21 | Golden | A tube skinned to two bones bends where the upper bone turns, ignoring its object's matrix, and casts a bent shadow. |
| M5-RND-22 | Golden | The editor's ground grid (`WorldView.grid`): 1 m and 10 m lines on y = 0 fading with distance, the X axis red and the Z axis blue, hidden behind a cube standing on the origin. |
| M5-RND-23 | Golden + JS unit | Gizmo lines (`WorldView.lines`, `render.gizmos`): a constant width on screen, faint behind a cube, cut at the near plane. `Gizmos` draws through `matrix` in `color` (lines, rays, a cube's 12 edges, a sphere's three circles, a frustum along -z) and `present` hands them to one camera, replacing what it had. |
| M5-RND-24 | Golden + unit + JS unit | Strokes (`WorldView.strokes`, `render.stroke`, `LineRenderer2D`): capsules a width in world units with round joins and caps, soft edges, a 2-pixel line still shows, hidden behind a cube; segments follow their object, a closed loop joins the last point to the first, a camera's layers hide them, `remove` drops them; the component sends its points flat once per frame and `render.remove` on destroy. |
| M5-RND-25 | Golden + unit + JS unit | Fills (`tessellate_fill`, `WorldView.fills`, `LineRenderer2D.fillColor`): a square fills with two triangles covering its area, a self-crossing star has a hollow middle with even-odd and a solid one with non-zero, broken points are skipped; rendered fills sit under their outline and a see-through fill blends; fills follow their object and a width of 0 draws no outline; `Shapes` (native since 2026-10-22, the JS unit moved to `M9-API-1600`..`1602`: rectangles, rounded rectangles, circles, ellipses, arcs, pies, regular polygons, Béziers, cardinal curves through every point, tension 0 straight, closed curves). Shapes draw by `sortingOrder`, then the order they were made, each fill with its outline (`WorldView.shapes`). |
| M5-RND-26 | Unit | A `Mirror` without a normal faces its local +z on a quad (the mirror wall of `examples/materials`) and +y on anything else; a written normal wins; a quad `MeshRenderer` added after the mirror turns it (`crates/platypus_app/src/render_sync.rs`). |
| M5-RND-27 | Unit | A camera with `targetCanvas` gets a render texture of its `<canvas>` box once it is laid out (none before, and it draws nothing, not on the screen either), made again only when the size changes, removed when the camera goes back to the screen (`crates/platypus_app/src/world_view.rs`). |
| M5-TXT-01 | Unit + JS unit | `TextMesh` (`render.text`): its panel fits the text (wider for longer text, two lines for a line break, wrapped and taller at `maxWidth`), takes the colour as its tint and `pixelsPerUnit` as its scale, and isn't interactive; the component sends its text and look once per frame and `render.remove` on destroy. `examples/shapes` shows it in the window. |
| M5-SPL-01 | JS unit | `Spline`: passes through its knots, auto tangents match GDI's cardinal curve, linear knots are straight and bezier knots use their handles, `evaluate` goes by distance across uneven segments, closed splines join back, `nearest` finds the closest point, knots can be inserted, moved, re-moded (an auto knot turned bezier keeps its shape) and removed. `SplineAnimate` moves its object along the path (loop, ping-pong, once), facing along it, and in a container's space. Since 2026-10-22 `Spline` is native: its cases are `M9-API-1603`..`1605` (QuickJS) and `M9-TS-3112` (compiled); the `SplineAnimate` case is `M9-TS-3116` (compiled, native component). |
| M5-PRE-01 | JS unit | `Prefab`: captured from a live tree, copies are independent and placed where asked, references inside point at the copy's objects and outside ones are dropped; later changes to the original don't leak in; JSON round trip; copies from a file save its path; other data is refused. |
| M5-AST-01 | Unit | The asset watcher reports changed files by game path once settled (not builds); a texture whose file changes loads again under its id with its new size, a model again with the same mesh ids, other files change nothing. |
| M5-AST-02 | JS unit | `Assets.onChanged` listeners hear changed paths until stopped; a throwing listener doesn't stop the others. |
| M5-AST-03 | Bun unit | `scripts/assets.ts`: assets (not code, builds or config) get a `.meta` with a GUID and their kind's importer; reruns change nothing; a moved file's meta follows it with its GUID; orphans are reported and pruned only on request. |
| M5-AST-04 | Unit | The engine reads `.meta` files into paths, GUIDs and importers (sorted; packages and broken metas skipped). |
| M5-AST-05 | JS unit | GUID lookups both ways; `"guid:..."` texture and sound sources; importer settings as `Texture.load` defaults (options win) and a streamed sound; scenes save GUIDs and load a renamed texture by its GUID. |
| M5-CLO-01 | Unit | The cloth solver: a grid pinned along an edge hangs about its length below the pins, keeps its edges' lengths, and its pins follow the object; a falling sheet drapes over a sphere without entering it; seams weld into one particle; capsules push points out sideways. |
| M5-CLO-02 | Unit | The app's cloth system: a plane pinned along an edge hangs (the far edge swings down), its mesh gets normals each step with one upload queued; cloths go with their objects; unknown ops fail. |
| M5-CLO-03 | JS unit | `Cloth` sends its settings, pin box and colliders, draws a simulated copy of its renderer's mesh, and gives the original back (freeing the copy) when removed. |
| M5-AST-06 | Unit | Cooking: BC1 / BC3 blocks round-trip closely (one-way gradients tightly), cut-outs keep their holes and smooth alpha its steps; cooked textures and models save and load back (models under fresh ids, descriptions renumbered); a linear request doesn't take an sRGB cook; a newer source makes the cook stale. |
| M5-MAT-01 | Unit | Tangents made from UVs point along increasing u with the bitangent (up the image) on the side `w` says; mirrored UVs flip it; every primitive's tangents are unit length and perpendicular to its normals. |
| M5-MAT-02 | JS unit | `Material` sends its maps, specular colour, rendering mode, cut-off and double-sidedness with `render.meshRenderer`; `with()` changes one setting and keeps the rest; scenes save the settings that differ from the defaults (and textures' `linear` / `anisoLevel`) and load them back. |
| ~~M5-RB-03~~ | Integration | A `CharacterController` walking with `simpleMove` along a floor covers the expected distance, stays grounded and keeps its capsule on the floor. (removed 2026-10-28: QuickJS removed) |
| M5-JNT-01 | Integration | Joints in `platypus_physics`: a rope keeps a ball within its length of a world anchor, a ball joint keeps a pendulum's length, a motorised hinge turns, a spring settles near its rest length; bad joints are refused; removing one works. |
| ~~M5-JNT-02~~ | Integration | Through the components: a `Rope` from a world point holds a weight about its length below; a `HingeJoint` with a motor turns its wheel. (removed 2026-10-28: QuickJS removed) |
| M5-AUD-01 | JS unit | `AudioSource`: a 2D source plays its clip on awake (path clips load once) and applies volume, pitch and mute to what's playing; pause / unPause / stop; a 3D source plays from an emitter that follows its object (only real moves are sent) and is removed with it; one-shots don't interrupt `play()`; `playClipAtPoint` removes its emitter when the sound ends. |
| M5-AUD-02 | JS unit | `AudioListener` sends its pose on awake and when it moves or turns; `AudioListener.volume` sets the master volume. |
| M5-TEX-01 | Unit + JS unit | Textures: `Texture.load` sends the file and settings and gets its size from `__platypus_textures` (`whenLoaded`, failures reject); `Texture.create` sends sRGB bytes top row first from linear colours bottom row first; materials carry a texture and tiling to `MeshRenderer`; the app decodes pixels into uploads, refusing mismatched sizes and paths outside the game; mip levels average in linear light, weighted by alpha. |
| M5-TEX-02 | Unit + JS unit | Sprites: `SpriteRenderer` sends its sprite (rect, pivot, pixels per unit, colour, flips) and clearing it removes the quad; `Sprite.grid` cuts sheets left to right, top to bottom; the app sizes the quad by pixels per unit, puts the pivot on the object's origin and flips by UV. |
| M5-RND-08 | Golden | Textured meshes and sprites: a tiled, mipmapped checker floor, a textured cube and an offset sphere, a see-through cube using a texture's alpha, a missing texture drawing the magenta checker, and point-filtered sprites upright and flipped. |
| M5-PRT-01 | Unit | Particle simulation (`crates/platypus_app/src/particles.rs`): rate and bursts emit on time, particles die after their lifetime, `stop` lets them finish; one-shot systems stop after their duration and keep to `maxParticles`; gravity pulls local particles down in the world whatever the object's rotation; cones spray within their angle from their disc; size and colour over lifetime and texture-sheet frames; additive quads; unknown settings are refused. |
| M5-PRT-02 | JS unit | `ParticleSystem` sends its settings on awake and again only when they change (nested edits too); `play` / `stop` / `pause` / `emit` become ops; `__platypus_particles` reports update `particleCount` / `isPlaying` and fire `onStopped` and `stopAction: "destroy"`. |
| M5-RND-09 | Golden | Glows: bloom (HDR world pass, threshold, intensity, scatter) on a hot emissive bar, an additive sphere, additive soft spots, and a spot light's beam (soft edges, fading along its length). |
| ~~M5-RB2D-01~~ | Integration | 2D physics through the app's sync (`tests/fixtures/src/physics2d.ts`): a box at z = 2 falls through a 2D trigger onto an edge at z = 0 (`onTriggerEnter2D`, `onCollisionEnter2D`), rests on it and keeps its z and its x/y rotation; a circle rolls down an edge slope; a capsule with `freezeRotation` stands upright; a polygon lands; `Physics2D.raycast` hits the trigger above the box. (removed 2026-10-28: QuickJS removed) |
| M5-RB2D-02 | JS unit | 2D colliders: boxes and circles become slabs `Physics2D.depth` deep (circles turned to face z), polygons convex slabs, edges static meshes; `Rigidbody2D` keeps to the plane (constraints), speaks Vector2 and degrees, reads spin from the engine's angular velocity; `Physics2D.gravity`. |
| M5-CUR-01 | JS unit | Game mouse input: `mousePosition`, mouse buttons (`getMouseButton*`, Fire1), raw `mouseDelta` adding up within a frame (y up), `getAxis("Mouse X" / "Mouse Y" / "Mouse ScrollWheel")`; `Cursor.visible` / `lockState` / `setCursor` become `cursor.*` ops. Showing, locking and images need the window: a manual check. |
| M5-APP-01 | Unit | The game's manifest comes from its `package.json` (`name`, `version`, `author`, and `platypus.title` / `company` / `identifier` / `icon`), with the folder name and defaults when missing; `__platypus_info` carries the app and system sections and later GPU / screen additions. |
| M5-APP-02 | JS unit | `Application` and `SystemInfo` read `__platypus_info` (defaults before it exists); `Application.quit()` is an op. |
| M5-APP-04 | Unit | The log goes to `Player.log` in the game's settings folder (or `PLATYPUS_LOG_FILE`); the last run's is kept as `Player-prev.log`. |
| M5-APP-11 | Unit + JS unit | Arguments after `--` on `platypus-app`'s command line go to scripts as `Application.args` (Platypus's own options before it still apply); a copy each read. |
| M5-APP-12 | JS unit + Manual | `Application.quit(code)` sends `app.quit` with a whole exit code (0 by default) and `platypus-app` exits with it (checked by hand: the md-reader's `--root` exits with 2). |
| M5-APP-03 | Unit | `platypus-app` without a game argument runs the current folder; the game folder may come before or after the options, and a second folder or an unknown option is an error. |
| M5-APP-05 | Unit | winit's `Focused` and `Occluded` window events become `InputEvent::Focused` / `Occluded`. |
| M5-APP-06 | Integration | Muting the mixer for the background silences everything and fades back to the scripts' master volume, including a master set while muted. |
| M5-APP-07 | Unit | Losing focus or minimising (0 × 0 or occluded) pauses unless `runInBackground` (or a screenshot run); pause and focus changes are reported once each, and again to reloaded scripts; the fixed clock caps catch-up at five ticks and restarts after a pause with a single tick. |
| M5-APP-08 | Unit | The `targetFrameRate` cap is a frame interval only with vsync off, a positive rate and no screenshot run. |
| M5-APP-09 | Unit | `platypus.runInBackground` comes from the manifest (off by default); `runInBackground` and `targetFrameRate` set by scripts go into `__platypus_info` for reloads. |
| M5-APP-10 | JS unit | `Application.runInBackground` reads the engine's value and sends `app.runInBackground`; `__platypus_focus` updates `isFocused` / `isPaused`, calls `onFocusChanged` listeners (until unsubscribed, a throwing one doesn't stop the rest) and `onApplicationPause` then `onApplicationFocus` on components of active objects only. |
| M5-GLB-01 | Unit | glTF loading (`tests/fixtures/assets/house.glb`, made by `make_house.py`): each primitive becomes an engine mesh (normals made up when missing), embedded images become textures with their sampler's filter, the description has nodes (names, TRS, children, primitives), roots and materials (colour, roughness to smoothness, unlit, texture); buffers and images outside the game folder are refused; mesh colliders resolve a render mesh (engine ids past f32 precision too), scaled. |
| M5-FBX-01 | Unit | FBX loading (`tests/fixtures/assets/cube.fbx`, ASCII, made by `make_fbx.py`): a Z-up centimetre file comes in as metres, Y-up: the cube one metre up and one metre across, its empty child half a metre above it in the world, one root (`crates/platypus_app/src/models_fbx.rs`). |
| M5-FBX-02 | Unit | FBX loading: faces split into one engine mesh per material (corners shared only where position, normal and UV are), material colours, a texture named by the file loaded once from beside it. |
| M5-FBX-03 | Unit | FBX loading: a file that isn't FBX is an error; paths outside the game folder are refused. |
| M5-FBX-04 | Unit | FBX skins (`rig.fbx`): one skin with the bones Root and Tip, inverse bind matrices from the clusters (Tip's undoes its metre), the mesh node pointing at it, four weights per vertex summing to 1, the upper half following Tip. |
| M5-FBX-05 | Unit | FBX takes: the take "Bend" is baked into keys, Tip's rotation ending at 90 degrees about X after one second. |
| M5-FBX-06 | Unit | An FBX's `.meta` importer `scaleFactor` scales it (2: the cube is 2 m across and its node twice as high); a missing or non-positive factor is 1 (`models_fbx.rs`). |
| M5-GLB-02 | JS unit | `Model.load` loads once per path; `instantiate` builds the node tree as GameObjects (one child per part when a node has several), with materials and textures from the model, mesh colliders on request (`renderMesh` shapes), even when placed before loading finished; failures reject `whenLoaded` and place nothing. |
| M5-RND-10 | Golden | Directional shadows: a soft-shadowing sun over a cube, sphere, capsule and a floating plank whose shadow lands on the sphere and the floor (shadow map fitted to the camera, normal offset and slope bias, 3 × 3 PCF). |
| M5-RB-04 | JS unit | Colliders resize when their object or a parent is scaled, and when reparented (the old shape is removed); setting the same scale rebuilds nothing. |
| M5-LIN-01 | JS unit | `LineRenderer`: a tube has rings at its radius around a Catmull-Rom smoothed path through every point; it redraws only when its points change. |
| M5-RND-11 | Golden | PBR under a procedural sky: spheres sweeping smoothness (columns) and metallic (rows) reflect the sky's cubemap at roughness-matched mips, a smooth dark floor reflects it, and the camera shows the sky behind everything (skybox clear). |
| M5-RND-12 | Golden | A planar mirror: a tinted metallic quad reflects the scene from the reflected camera (projection flipped to keep winding, a clip plane dropping what's behind the mirror: the yellow cube there never shows), sampled in screen space. |
| M5-RND-13 | Golden | A box-projected reflection probe in a room: a chrome ball reflects the red, green and blue walls, the ceiling, the open side and the gold ball (whose rougher reflection is blurrier), from the probe's six-face cubemap. |
| M5-RND-14 | Golden | Quality low and high side by side: half render scale, no MSAA and a small hard shadow map against 4x MSAA, full scale and a big soft (5 x 5) shadow map, on thin leaning bars and their shadows. |
| M5-RND-15 | Golden | Culling masks: a sun that lights layers 0 and 1 (casting their shadows), a red lamp that lights only layer 2, and a mirror that leaves layer 1 out of its reflection. |
| M5-RND-17 | Golden | Material maps and modes under a sky: a normal-mapped cube (round bumps lit from the side), an occlusion-striped sphere, a specular-workflow sphere (green reflectance), an emission-mapped cube with a detail checker, a double-sided cut-out leaf whose shadow has its holes, and a faded sphere next to a transparent one in front of a red bar. |
| M5-RND-18 | Golden + JS unit | Post-processing: the same bright scene clipped, with neutral tonemapping, with ACES a stop darker, and with ACES plus FXAA (which changes only pixels near edges, the thin bar's among them); `RenderSettings.tonemapping` / `postExposure` send `render.post`, `Camera.antialiasing` goes out with the camera op. |
| M5-RND-19 | Golden | A second camera draws the scene into a render texture (yellow background, from behind) before the screen, and a monitor quad in the main view shows it. |
| M5-RTX-01 | JS unit | `RenderTexture` sends its size (`render.renderTexture`) and `setSize` resends; `Camera.targetTexture` goes out with the camera op (null clears it); a texture camera isn't `Camera.main`. |
| M5-RND-20 | Golden + Integration | Shadows: posts receding into the distance under four sun cascades, a cube under a spot light, a ring of pillars round a point light (six faces); 4 + 1 + 6 maps drawn once a frame, and a reflection probe refreshed every frame adds none. |
| M5-SHD-01 | Unit | Shadow planning: cascades grow with distance and each covers its slice; spot (1 layer) and point (6) lights nearest the camera share a 24-layer budget; a point light's +x face sees what's to its +x. |
| M5-SHD-02 | JS unit | `QualitySettings.shadowCascades` rounds to 1, 2 or 4 and goes out with `render.shadowSettings`; levels set it (Low 1, Medium 2, High and Ultra 4). |
| M5-RND-16 | Golden | Screen UI with `backdrop-filter: blur()` over the 3D world blurs the world behind it (sharp stripes outside the frosted panel, smooth ones inside), drawn the app's way: the world into the backdrop texture, the UI over a copy of it. |
| M5-CUL-01 | Unit | Frustums from perspective and orthographic view-projections keep boxes in view (and big ones reaching in) and drop ones behind, beside or past the far plane; lights' spheres count while their range reaches in; rotated boxes grow to hold their corners. |
| M5-CUL-02 | Integration | A camera looking down skips a mesh far to the side, a quad behind it and a point light out of reach (`stats()` counts them), and doesn't draw a plank above it whose shadow still lands on the floor. |
| M5-CUL-03 | Unit + Integration | `WorldRenderer::seen` (animation culling): meshes with a `visibility_key` are reported when in a view or when a shadow caster in a shadow map whose shadow can fall in view (the plank above the camera; not when it casts nothing, nor a figure behind a camera looking along the ground under a high sun, but yes under a low sun behind the camera); untracked meshes are not reported; a skinned box holds every bone's image of the bind-pose box; shadow volumes reach back past their near plane. |
| M5-CUL-04 | Unit | `Renderer.isVisible` (`platypus_render_api` `visibility.rs`, the app's `anim_cull.rs`): a renderer is watched from the first time a script asks (false until a frame has been drawn watching it), with no animator culling at all; mesh and skinned renderers are numbered apart (skinned from `SKIN_BASE`); the host's report after each frame says which were seen. |
| M5-CUL-07 | Unit + Integration | Bone matrices: the app's cache (`bone_cache.rs`) keeps a skeleton's run while none of its bones moved (the list kept in place) and works out exactly the moved ones' again (also when asked before `update_world`), the parts of one figure sharing a run; a removed skin lays the list out again. The renderer sends only the drawn figures' runs (in a view or a shadow map; `WorldStats::bones`), once for the shadow pass and every view sharing the list, and two views over one list draw the same frame as one. |
| M5-CUL-06 | Integration | A camera drawing into a render texture (how a secondary window shows the world: windows draw no world of their own) counts for `seen()`: a figure the screen's camera looks away from is reported once a render-texture camera looks at it. |
| M5-CUL-05 | Integration | Skinned meshes are frustum-culled by their bind-pose box under every bone (one under the camera drawn, one beside it and one far away culled, counted in `stats()`), casters outside every shadow layer are left out of the shadow maps (`WorldStats::shadow_casters`: the far one), and `seen()` uses the same boxes. |
| ~~M5-LAY-01~~ | Integration | `scene.layer`: objects start on layer 0, keep the layer set, refuse ones outside 0 to 31; unknown objects read as 0. (removed 2026-10-28: QuickJS removed) |
| M5-LAY-02 | Unit | Cameras draw only the layers in their culling mask, and a layer's things only out to its cull distance, measured along the view or (spherical) straight from the camera. |
| M5-LAY-03 | JS unit | `LayerMask` names (built-ins and the manifest's, bad entries skipped), `getMask` / `contains`; `GameObject.layer` sends and range-checks; `Camera.cullingMask` (signed masks made unsigned), `layerCullDistances` (copies) and `layerCullSpherical` go out with `render.camera`; `fieldOfView` is clamped to 1 to 179 and converts to and from `horizontalFieldOfView`. |
| M5-LAY-04 | JS unit | `Light.cullingMask`, `ReflectionProbe.cullingMask` and `Mirror.cullingMask` go out with their ops, unsigned (all layers by default). |
| M5-LOD-01 | Unit | A LOD group shows its detailed renderer up close, the simple one farther off and nothing when tiny; `lodBias` 2 keeps detail twice as far; a forced level wins at any distance. |
| M5-LOD-03 | Rust unit | `QualitySettings.maximumLodLevel` skips the more detailed LOD levels (a culled group stays culled). |
| M5-LOD-04 | Rust unit | With `fadeTransitionWidth`, the level above a LOD transition dithers out while the next dithers in over that share of the height (complementary shares); outside it levels draw whole (`world_view.rs`). |
| M5-LOD-05 | Integration | Cross-fading meshes (`MeshInstance::lod_fade` / `lod_fade_in`) share the pixels of one cube with no gaps, half dithered out is about half the pixels (`platypus_render` `tests/world.rs`). |
| M5-CUL-03 | Unit | `Shadows::distance`: a spot or point light whose lit sphere is wholly past it casts no shadow; the sun's shortens its cascades but never lengthens them (`shadows.rs`). |
| M7-BAKE-01 | Unit | An empty scene under a sky bakes to that sky on every face, and any normal samples the same colour (`crates/platypus_bake`). |
| M7-BAKE-02 | Unit | A baked point light lights open ground by the renderer's falloff and leaves shadow under a plate; a face turned from the light stays dark. |
| M7-BAKE-03 | Unit | Light bounces off a red wall onto the facing cube face (and is gone with 0 bounces); the open side sees the sky. |
| M7-BAKE-04 | Unit | Probes buried in a solid take the air round them. |
| M7-BAKE-05 | Unit | `Baked::sample` blends neighbouring probes and clamps outside the grid. |
| M7-BAKE-06 | Unit | An empty box or too many probes is refused. |
| M7-BAKE-07 | Unit | The f32 to half conversion for the probe texture round-trips light values and saturates (`platypus_render::world::baked`). |
| M7-BAKE-08 | Integration | With baked probes bound, a surface with no lights and no ambient takes its colour from the grid's face for its normal (`platypus_render` `tests/world.rs`). |
| M7-BAKE-09 | Unit | `Lightmapping` settings clamp, `bake()` and `clear()` make one request, and the host's status shows as `isBaking` / `progress` / `isBaked` / `error` (`platypus_engine_api::lightmapping`). |
| M7-BAKE-10 | Unit | A bake in the app: gathers a `contributeGi` plane and a baked lamp, runs on its thread to a 5 x 2 x 5 grid, and the baked lamp leaves the live list until `clear()` (`world_view.rs`). |
| M5-LOD-06 | Rust unit | An `autoSize` LOD group measures its renderers: a 1 m cube picks levels by its own size, whatever size the group declares (`world_view.rs`). |
| M5-CUL-04 | Rust unit | `WorldViews::views` drops meshes outside the camera frustum before copying them (counted in `WorldView::precull` and so in `RenderStats.culledMeshes`), unless a light casts shadows, a mirror or probe is present, or the mesh is skinned (`world_view.rs`). |
| M7-TILE-01 | Unit | Tiled lights: each screen tile lists the lights whose range sphere reaches it (directional lights and ones round the camera in every tile, out-of-view ones in none) (`platypus_render` `world/tiles.rs`). |
| M7-TILE-02 | Unit | A viewport that is not a whole number of tiles and an empty light list still tile (`tiles.rs`). |
| M7-TILE-03 | Integration | A scene with 18 lights draws the same pixels with tiled light lists as looping over every light (`tests/world.rs`). |
| M7-TILE-04 | Unit | A view past 1.5 megapixels is cut in depth too (16 exponential slices, 128 px tiles): a light is only in the slices its sphere spans (`tiles.rs`). |
| M7-TILE-05 | Unit | Slice boundaries: depth 0.5 m starts slice 1, two slices per doubling, the last slice takes everything beyond; grid size by viewport (`tiles.rs`). |
| M7-TILE-06 | Integration | A 1600x1000 view with 18 lights (clustered lists) draws the same pixels as looping over every light (`tests/world.rs`). |
| M5-RND-29 | Integration | The depth pre-pass draws exactly the picture the main pass alone draws (overlapping cube, sphere and plane under a sun; `tests/world.rs`). |
| M5-RND-28 | Integration | `Material.nearFadeDistance`: a big unlit card fills the view without it, is mostly dithered away at 0.4 m with a 4 m fade, partly at 2 m, and whole at 6 m (`platypus_render` `tests/world.rs`). |
| M5-LOD-02 | JS unit | `LODGroup` sends transition heights and renderer ids per level, hands out copies, forces levels and refuses heights that go up. |
| M5-DSP-01 | Unit | Window modes this platform lacks fall back to the nearest it has (no exclusive fullscreen on Wayland, only fullscreen on phones); mode names round-trip. |
| M5-DSP-02 | Unit | Saved display settings override the manifest's `platypus.display`; bad values are ignored; saving and reading back is exact. |
| M5-DSP-03 | JS unit | `Screen` reads the engine's display state (mode, window size, supported modes, monitor resolutions) and sends `screen.set`; `Application.targetFrameRate` and `QualitySettings.vSyncCount` go to the engine; quality choices are saved to prefs and come back on the next launch without being saved again. |
| M5-DSP-04 | Unit + JS unit | Exclusive fullscreen without a size takes the monitor's current resolution and rate (not the smallest mode), an explicit size is kept, and leaving fullscreen goes back to the remembered window size; `Screen.fullScreenMode` / `fullScreen` ask for a mode without a size. |
| M5-DSP-05 | Unit | `display::centered_position`: the main window opens centred on the primary monitor when windowed (outer size, so the frame counts), never above or left of the monitor's origin when it is bigger; fullscreen, maximized and screenshot runs are left alone (`platypus_platform`). |
| M5-PRF-01 | Unit | The prefs file saves and loads back (making its folders), skips unchanged writes, and a broken file starts afresh. |
| M5-PRF-02 | JS unit | `PlayerPrefs` reads what the engine loaded (fallbacks for missing keys and wrong types, ints truncated) and sends set / delete / deleteAll / save. |
| M5-QUA-02 | JS unit | Texture quality: `QualitySettings.anisotropicFiltering` and `globalTextureMipmapLimit` (clamped 0 to 3) go out with the quality op and come with each level. |
| M5-QUA-01 | JS unit | `QualitySettings`: levels (Low / Medium / High / Ultra) send the quality and shadow ops together; single settings change on their own (anti-aliasing rounded to 1 / 2 / 4 / 8, render scale clamped); unknown levels throw; `lodBias` goes out with the quality op; the manifest picks the default level and overrides levels. |
| M5-MSH-02 | JS unit | `MeshRenderer` sends its mesh (primitive or script `Mesh`) and material and resends on change; `Mesh.create` sends flat arrays and `destroy` removes it; `Light` and `RenderSettings.ambientLight` ops; `shadowCastingMode` reaches the op; `Mirror` (quads along +z) and `ReflectionProbe` (size, resolution, box projection, `renderProbe`) ops; `createPrimitive` adds the mesh and the matching collider. |
| M5-RND-07 | Golden | Lit primitives: a plane, cube, sphere and capsule under a directional and a point light, an unlit emissive cube and a see-through cylinder. |
| M5-SCN-01 | JS unit | Scene save → load round-trips objects, hierarchy, layers, enabled flags, engine and script components, `@property` values, references, shared meshes and textures and render settings exactly (saving again gives the same data); properties are set before `onAwake`; unknown components and values are skipped with warnings. |
| ~~M5-SCN-02~~ | Integration | In QuickJS, a component saves a scene (with `@property` fields and an engine `Light`), loads it back as the single scene and keeps itself with `dontDestroyOnLoad`; Rust's scene ends up with the loaded objects where they were saved. (removed 2026-10-28: QuickJS removed) |
| M5-SCN-03 | JS unit | `SceneManager`: the `Main` scene, additive loads, the active scene taking new objects, moving roots between scenes, unloading (not the last), events in order; single loads replacing all but `DontDestroyOnLoad`; `loadSceneAsync` from a file, failures rejecting; bad data refused. |
| M5-SCN-04 | JS unit | `GameObject.instantiate` copies objects with children and components; references inside the copy point at the copies, outside ones stay; world placement without a parent, local under one. |
| M5-SCN-05 | — | Asset references survive moving/renaming the file (GUID in `.meta`): covered by `M5-AST-05`. |
| M5-SCN-06 | JS unit | `HideFlags`: objects flagged `DontSave` (and their children) stay out of saved scenes; a camera on a `HideInHierarchy` object is never `Camera.main`. |
| M5-SCN-10 | Unit | Components of kinds the program doesn't register (a game's scripts, in the editor) are kept as data and saved back in their place among the object's components, with their other keys; references to and from them get the right file ids after renumbering; a second round trip gives the same data; copies carry them (`crates/platypus_scenes/src/data_tests.rs`). |
| M5-AST-07 | Integration (planned) | Cooking is deterministic: the same input gives byte-identical output. |
| M5-AST-08 | Integration (planned) | Cooking per platform: BC7 / BC5 for desktop, ASTC for mobile. |
| M5-RND-01 | Golden | A PBR sphere lit by a directional light. |
| M5-RND-02 | Golden | A cube casting a shadow onto a plane. |
| M5-RND-03 | Golden | IBL from a fixture HDRI on metallic and rough spheres. |
| M5-RND-04 | Benchmark | Sponza (or similar) scene frame time tracked over time. |

---

## M4 — Physics and audio

| ID | Kind | Checks |
|---|---|---|
| M4-PHY-01 | Integration | A dropped box lands on a plane and comes to rest at the right height. |
| ~~M4-PHY-02~~ | Integration | Collision enter/exit events reach TS components. (removed 2026-10-28: QuickJS removed) |
| M4-PHY-03 | Integration | Character controller walks up a step and stops at a wall. |
| M4-PHY-04 | Integration | Physics bodies survive a script hot reload. |
| M4-PHY-05 | Integration | Raycasts queued in a tick are answered after the step with the collider, distance and normal; misses report `-1` in the flat batch. |
| M4-PHY-06 | Integration | Bad physics ops (unknown kinds and shapes, missing bodies, zero directions, NaN) are rejected without changing the world; a triangle-mesh collider catches a ball. |
| M4-PHY-07 | Integration | A box kept in a plane (`constraints`: no z movement, turning only about z) stops under friction like a free one when shoved, stays in its plane when pushed along z, and is held where `position` puts it. |
| M4-PHY-07 | Integration | A shoved box stops from friction when its axes are locked to a plane (z movement and x/y turns locked); ignored until the rapier friction fix in TODO.md lands. |
| M4-PHY-08 | Integration | Contact points of a pair are read from either side after a step: a box resting on the floor touches it at the floor's top, normals point towards the side asking, normal impulses hold up its weight, friction pushes a shoved box back; a collision's start carries the relative velocity going in. |
| M4-AUD-01 | Integration | Playing a WAV (decoded and streamed) through `kira` with an offline backend produces non-silent output, and both are reported ended after they play out; undecodable files fail to load. |
| M4-AUD-02 | Integration | An emitter 1 m to the right pans right, fades at 10 m, is silent past its max distance, and pans left when moved to the left. |
| M4-AUD-03 | Integration | Volume and hard panning set the channel levels; a bus at ¼ volume scales what plays on it; muting the master silences everything; a stopped sound is reported ended once it has faded. |
| M4-AUD-04 | Unit | Gains convert to decibels (0 → silence); bad audio ops (unknown sounds, buses and emitters, NaN, unknown names) are rejected. |
| ACO-FX-01 | Integration | A bus made with effects passes the highest frequency until `fx lowpass 300` removes it, and passes it again at 22000. |
| ACO-FX-02 | Integration | `fx highpass` on a bus removes a steady (low) level. |
| ACO-FX-03 | Integration | A bus's reverb and echo leave a tail after the sound ended; with their wet level at 0 there is none. |
| ACO-FX-04 | Unit | An emitter has a low-pass; effects it lacks are ignored; unknown properties, a bus made without effects and unknown tracks are errors. |
| ACO-FX-05 | Integration | The master mix is track 0 with the full chain: `fx 0 lowpass 300` dulls everything. |
| ACO-MOD-01 | Unit | A sphere zone is full in its core, linear across the gradient, zero at the edge; inverted it is the opposite. |
| ACO-MOD-02 | Unit | A box zone uses its own half sizes (the tightest axis decides); the four curves agree at the ends and differ between. |
| ACO-MOD-03 | Unit | Zones blend from open with the later (higher priority) winning; frequencies glide on a log scale; an untouched filter stays exactly open. |
| ACO-MOD-04 | Unit | Walls multiply gains and cutoff ratios; an open occluder passes everything; side rays average; a source can ask for less occlusion. |
| ACO-MOD-05 | Unit | Sensor level falls with distance squared, is scaled by wall gain and sensitivity, and is 0 for a source with no loudness. |
| ACO-MOD-06 | Unit | Doppler: coming raises, leaving lowers, crossing and standing still change nothing; the level scales it; speeds are held under the speed of sound. |
| ACO-SYS-01 | Integration | A zone drives the master's low-pass and reverb by the listener's depth, sends only changes, and opens the track when the zone is removed. |
| ACO-SYS-02 | Integration | A box zone on a named bus drives its volume, measured in the object's scaled space. |
| ACO-SYS-03 | Integration | A source behind an occluder gets a low-pass and a quieter emitter; opening the occluder opens it again. |
| ACO-SYS-04 | Integration | A sensor hears each noise once, quieter through a wall, and not past its reach. |
| ACO-SYS-05 | Integration | Doppler changes a moving source's playback rate (higher coming, lower going, 1 when still). |
| ACO-SYS-06 | Integration | With a portal round a wall's end, a source behind the wall is heard from the portal's direction, duller by the edge rather than the wall; closing the portal puts it back behind the wall. |
| ACO-SYS-07 | Integration | A zone with `affectsSources` gives an emitter inside it the zone's reverb and low-pass, and leaves one outside alone; without the flag sources are untouched. |
| ACO-SYS-08 | Integration | A source behind the listener is dulled by the head cue; one ahead stays open. |
| ACO-MOD-07 | Unit | The head cue: ahead and to the side open, behind 4.5 kHz, above or below 9 kHz at full strength, off at 0, in between for diagonals. |
| ACO-MOD-09 | Unit | A cone is full inside its inner angle, fades to the outer angle, is beyond it quiet and dull; 360 is all round. |
| ACO-MOD-10 | Unit | Air's cutoff falls with distance (about 11 kHz at 100 m and 3 kHz at 300 m at strength 1), is held at 2.5 kHz, and is off at strength 0. |
| ACO-MOD-11 | Unit | The three tiers are smooth ovals with no lobes: omni is a circle, semi-directional is half at 75 degrees and a good deal behind, directional half at 45 and little behind; both fall steadily to the back; custom takes its own width and rear; presets ignore them. |
| ACO-MOD-12 | Unit | A pattern's quiet directions are duller (nulls held at -30 dB), and strength blends the pattern away. |
| ACO-SYS-09 | Integration | A directional (or cone) source is loud for a listener it faces and quiet and dull for one behind it; strength 0 makes it all round. |
| ACO-SYS-12 | Integration | A source with an inverse rolloff falls 6 dB per doubling (and 40 dB at 300 m with a 3 m minimum), its emitter is made with the mixer's own falloff moved out of the way, a bigger factor falls faster, and a default-rolloff source is left to the mixer. |
| ACO-MOD-13 | Unit | The rolloff laws: full within the minimum, inverse is min / d, linear reaches 0 at the maximum, exponential is a power of d / min, factor scales them, and all fall with distance. |
| ACO-SYS-11 | Integration | An `AudioSurface` names what an object is made of, round-trips through its scene-file kind and goes away with the object. |
| ACO-SYS-10 | Integration | A source 300 m away is duller than one 10 m away, more air is duller still, and a source with `airAbsorption` 0 keeps its highs. |
| ACO-MOD-08 | Unit | A portal's two legs combine (gains and cutoffs multiply, path adds); the way round wins only when it beats the wall by a tenth; a shut door in a leg or a closed portal loses it. |

---

## M5.e — Editor shell

| ID | Kind | Checks |
|---|---|---|
| M5-EDT-01 | Integration | Hierarchy panel shows the scene tree and updates when entities are added or removed. |
| M5-EDT-02 | Integration | Inspector shows `@property` fields; editing one changes the live component. |
| M5-EDT-03 | Integration | Undo/redo reverses and reapplies property edits and entity creation. |
| M5-EDT-04 | Benchmark | A 10,000-item virtualized list scrolls with layout + draw under **2 ms** per frame. |
| M5-EDT-05 | Manual | Dock, undock and resize panels; layout persists across restarts. |
| M5-EDT-06 | Integration | Virtual list: the mounted range is the rows in view plus overscan (a million rows mount a handful); scroll-to-index moves only as far as needed or aligns start / center / end, clamped. (`js/editor-ui/test/models.test.ts`) (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-07 | Integration | Virtual list keys: arrows, Home / End and Page Up / Down move the selection within bounds; other keys are ignored. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-08 | Integration | Tree view: flattening walks only expanded nodes (20,000 levels deep without overflowing); click selects, Ctrl toggles, Shift ranges from the anchor, Ctrl+Shift adds a range. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-09 | Integration | Tree view keys: Up / Down / Home / End / Page keys move, Right expands then enters, Left collapses then goes to the parent, Shift extends, Ctrl moves focus only, Ctrl+Space toggles; revealing a node expands its ancestors. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-10 | Integration | Docking: a tab dropped on a group's middle joins it; on an edge it splits the group (merging into a parent split the same way); emptied groups and single-child splits collapse; tabs reorder, activate and close; splitting a group by its only tab does nothing. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-11 | Integration | Docking geometry: splitters resize neighbours within the minimum; computed rects match the flex layout; drops find the group and zone (tab strip and middle: center; outer quarter: that side). (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-12 | Integration | Dock layouts save to JSON and load back equal; unknown tabs (and their empty groups) are dropped; malformed JSON gives null. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-13 | Integration | Menubar accelerators parse (`Ctrl+Shift+S`, `F5`, `Ctrl++`, `Del`), show normalized and match key presses by code and modifiers, searching submenus. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-14 | Integration | Menubar keys skip separators and disabled items, Right / Left open and close submenus or move between menus, Enter chooses, Escape closes a level at a time. The React `MenuBar` component test (`menubar.test.tsx`, through QuickJS) went with `js/`: the component is checked in the window (M5-EDT-21). (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| ~~M5-EDT-15~~ | Unit | The log capture layer keeps records (level, target, message plus fields) in order in a ring buffer read by sequence number (`logging.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M5-EDT-16~~ | Unit | `editor.openFile`: VS Code's `code -g file:line:col` by default when on PATH, else nothing to run; a `PLATYPUS_EDITOR_OPEN` template is split with quotes and fills `{file}` / `{line}` / `{col}`; relative paths resolve against the first root that has them (`editor.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M5-EDT-17~~ | Unit | `editor.*` ops are refused outside `platypus_editor`. (removed 2026-10-28: QuickJS removed) |
| M5-EDT-18 | Integration | Console code links: `path/file.ext:line[:col]`, Windows drives and backslashes, absolute Unix paths; URLs with ports and times aren't links. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-19 | Integration | Console: identical entries collapse with counts at the first one's place; level counts (debug as info); filters by level and by search over message and target. (native: `editor/test/models.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-20 | Integration | The log feed adds `Editor.logSince` records once, in order (records seen already are skipped), tells its listeners, and clearing empties it. (native: `editor/test/log.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-DND-01 | Integration | A press on a `draggable` element moved past 4 px drags it: `dragstart`, `drag`, `dragenter` / `dragleave` as the element under the pointer changes, `dragover`; no pointer events meanwhile; a prevented `dragover` accepts, so the release sends `drop` then `dragend` (detail 1), and no click. (`crates/web_ui_dom/tests/dnd.rs`) |
| M5-DND-02 | Integration | A drop nobody accepted ends with `dragleave` and `dragend` (detail 0); Escape cancels the same way; preventing `dragstart` leaves a normal move; a short press is still a click; elements without `draggable` don't drag. |
| M5-DND-03 | Integration | The drag image is the dragged element moved by the pointer's travel (drawn last, translucent, in a transform), or another element grabbed at a point (`SetDragImage`); it goes when the drag ends. |
| M5-DND-04 | Integration | Files from the system: `FileDragEnter` sends `dragenter` / `dragover` with the paths, moves change the target, `FileDrop` sends `drop` with the paths as the event's strings, `FileDragCancel` a `dragleave`. |
| M5-DND-05 | Unit | The app gathers winit's per-file hover / drop / cancel events into one `FileDragEnter`, moves only when the cursor moved, one `FileDrop` or `FileDragCancel` (`file_drop.rs`). |
| M5-DND-06 | JS unit | `PlatypusDragEvent`: one `dataTransfer` from `dragstart` to `drop` and `dragend` (`setData` / `getData` / `types`, `dropEffect`, `dropped`); `setDragImage` is a `dragImage` op; `draggable` is an attribute; system files arrive as `dataTransfer.files` with names and `"Files"` in `types`. |
| ~~M5-DND-07~~ | Unit | Project file ops: paths can't leave the project (`..`, absolute, drives); listings put folders first and skip dot files; copies come in renamed instead of overwriting, folders whole; moves refuse overwriting, moving into itself or the root (`project.rs`). (removed 2026-10-28: QuickJS removed) |
| M5-DND-08 | Integration | Project paths (join, parent, breadcrumbs, `canMoveInto`, sizes); without a project the file calls fail and `Editor.lastError` says why. (native: `editor/test/project.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| ~~M5-DND-09~~ | Integration | End to end through QuickJS and React (`tests/fixtures/dnd.js`): dragging the item onto the folder drops its data and `dragend` says dropped; system files dropped on the folder reach its `onDrop`. (removed 2026-10-28: QuickJS removed) |
| ~~M5-DND-10~~ | JS component | The project browser lists the folder from `editor.listDir`; files dropped on a folder row call `editor.copyIn` into it; a file dragged onto a folder calls `editor.move`, and onto itself isn't accepted. (removed 2026-10-29 with `js/`: a QuickJS React test; the file calls are M5-EDT-27 and M5-DND-12, the drops M5-DND-11) |
| M5-DND-11 | Manual | In the window (`platypus_editor <project>`): drag a file from Explorer / Finder onto the Project panel and onto a folder in it (copied there); drag an item onto a folder or breadcrumb (moved); the drag image follows the pointer and the cursor shows whether it can drop. |
| M5-EDT-21 | Manual | `platypus_editor --screenshot out.png` (or `bun run screenshots editor`): menubar, Hierarchy tree with icons and chevrons, Scene / Inspector placeholders, Console with coloured levels, counts and underlined code links, status bar. Checked by eye, also with a menu and submenu open and with tabs docked elsewhere. |
| M5-EDT-22 | Integration | Scene view camera (`scene-camera.ts`): yaw / pitch agree with the rotation; look keeps the eye, orbit the pivot; pan moves a view height per view height dragged; zoom scales and clamps the distance; fly speeds up with distance and Shift; F frames a sphere; the axis gizmo snaps to an axis and lists the axes farthest first. (native: `editor/test/scene-camera.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-23 | Manual | `platypus_editor --screenshot`: the Scene panel shows the demo scene through the see-through panel with the ground grid, SceneIcons (sun, bulb, spot, camera, speaker, probe) at their objects and the orientation gizmo in the corner; the Hierarchy lists the live objects. In the window: right-drag looks (WASD / QE fly, Shift faster), middle-drag pans, the wheel zooms, Alt+left-drag orbits, F frames the selection, clicking an icon selects its object (and the Hierarchy row) and shows its wire gizmos (frustum, light range / cone / rays, probe box, audio distances), clicking a gizmo axis looks along it and the centre toggles Persp / Iso; Q / W / E / R (or the toolbar) pick view / move / rotate / scale handles on the last selected object, which light up on hover and drag it; the Game tab shows the main camera. |
| M5-EDT-24 | Integration | Transform handles (`handles.ts`): axes a constant length on screen; the pointer picks the centre or the nearest axis or ring (front arcs only); moving follows the pointer along local axes (Ctrl snaps to 1 m) or in the view plane; rings turn about their axis (Ctrl snaps to 15°); scale by the ratio along an axis, or uniformly from the centre, never below 0.01. (native: `editor/test/handles.test.ts`, run by `tools/platypus_ts_tests/tests/ui/editor_models.rs` in every GC mode) |
| M5-EDT-25 | Unit | The editor's log capture (`platypus_app` `logging.rs` `CaptureLayer` into `platypus_engine_api::editor`): records keep level, target and message plus fields in order (replaces M5-EDT-15). |
| M5-EDT-26 | Unit | `Editor.openFile`: VS Code's `code -g file:line:col` by default when on PATH, else nothing to run; a `PLATYPUS_EDITOR_OPEN` template is split with quotes and fills `{file}` / `{line}` / `{col}`; relative paths resolve against the first root that has them (`crates/platypus_engine_api/src/editor/open.rs`; replaces M5-EDT-16). |
| M5-EDT-27 | Unit | The `Editor` namespace works only with a project (`platypus-app editor --project <folder>`): without one the log keeps nothing and file calls fail with `lastError`; with one, `logSince` gives records after a sequence number, `listDir` lists, and `copyIn` refuses paths not dropped on the window (`editor.rs`; replaces M5-EDT-17). |
| M5-EDT-28 | Integration | The native editor builds (`platypus_build::build` of `editor/`) and a windowless `platypus-app editor --project examples/arcade --bench` run of 430 frames, clicking Hierarchy rows, the dock's tabs (Project and back to Console), Clear, Collapse and the Scene view, ends cleanly with no crash, panic or error in the log and every click finding its text (`tools/platypus_build/tests/editor_smoke.rs`; needs a built host, `PLATYPUS_HOST` or the newest `build/{release,debug}/platypus-app`, and a GPU; about 4 s release, 6 s debug). |
| M5-EDT-29 | Integration | The Scene view keeps its own camera after the Game tab and back: a `--bench-shots` run of the editor (Scene, Game, Scene) whose Scene view pixels match before and after (grid and icons, not the game camera's view) (`tools/platypus_build/tests/editor_smoke.rs`; needs a built host and a GPU). |
| M5-EDT-30 | Integration | Selecting Cube in the Hierarchy reaches the Scene view and the Inspector: a `--bench-shots` run of the editor finds the Inspector's "1 selected: Cube" and the Scene view's pixels change round the cube (its move handles; Cube has no icon or wire gizmo) (`tools/platypus_build/tests/editor_smoke.rs`; needs a built host and a GPU). |
| M5-DND-12 | Unit | Project file ops: paths can't leave the project (`..`, absolute, drives); listings put folders first and skip dot files; copies come in renamed instead of overwriting, folders whole; moves refuse overwriting, moving into itself or the root and take an asset's `.meta` along; listings leave `.meta` files out (`crates/platypus_engine_api/src/editor/project.rs`; replaces M5-DND-07). |
| M5-EFS-02 | Unit | `Editor.writeText` makes the folders, replaces the old file whole (no temporary file left), refuses folders and paths outside the project; `readText` reads it back and refuses folders and missing files (`crates/platypus_engine_api/src/editor/files.rs`). |
| M5-EFS-03 | Unit | `exists` / `stat` (folder, size, modification time) of project paths; `createDir` makes nested folders and refuses existing ones; `freeName` numbers a taken name (`files.rs`). |
| M5-EFS-04 | Unit | `rename` stays in the item's folder, takes its `.meta` along, refuses taken and unusable names (separators, `..`, spaces round it) and the root; a change of case only is allowed (`files.rs`). |
| M5-EFS-05 | Unit | `trash` moves an item and its `.meta` into `.platypus/trash/<id>/` beside a note of where it was; `restore` puts it back once, and refuses when something new is in its place; the trash itself, the root and outside paths are refused (`files.rs`). |
| M5-UNDO-01 | Unit | `EditorScene.snapshot` of an object with children and components, destroyed, then `restore`d at its old sibling place (or under a parent) builds it again the same; bad text makes nothing (`crates/platypus_scenes/src/editor_tests.rs`). |
| M5-UNDO-02 | Integration | Undo history (`editor/src/history.ts`): commands run, undo and redo in order with their labels; a new command drops what was undone (`editor/test/history.test.ts`). |
| M5-UNDO-03 | Integration | Undo history: commands with the same merge key fold into one entry (a drag); `record` keeps a command without running it. |
| M5-UNDO-04 | Integration | Undo history: the saved position (dirty flag) follows undo, redo and merging; the size cap drops the oldest entries and, past the saved one, leaves the history dirty for good; clearing. |
| M5-UNDO-05 | Integration | Undo history: a group runs in order and undoes in reverse. |
| M5-UNDO-06 | Integration | Editor smoke: Delete on Cube, Ctrl+Z, Ctrl+Y, Ctrl+Z, Ctrl+D (duplicate) and dragging Sphere onto Floor in the Hierarchy then Ctrl+Z, each reported in the status bar (`tools/platypus_build/tests/editor_smoke.rs`). |
| M5-UNDO-07 | Unit | Copies are named like Unity's (`duplicateName`): "Cube" -> "Cube (1)", then "Cube (2)", a copy of a copy takes the next free number, after the highest; other names and non-number brackets are left alone (`editor/test/models.test.ts`). |
| M5-UNDO-08 | Integration | Editor smoke: a CameraFollow's target picked in the object picker; deleting the target and undoing points the target at the rebuilt object ("Restored ..." in the log, and the saved scene keeps the reference); Ctrl+D on Sphere makes "Sphere (1)" (`editor_smoke.rs`). |
| M5-SCN-11 | Unit | `EditorScene.saveScene` writes the active scene to a project file (pretty JSON, the scene named after the file), `newScene` empties the world, `openScene` loads the file again with its path; a missing file or a path outside the project fails with `Editor.lastError` (`editor_tests.rs`). |
| M5-SCN-12 | Unit | `platypus_core::meta::ensure` gives an asset (a scene file) one `.meta` with a GUID and keeps it; a file that isn't an asset gets none; `.fbx` is a model (`crates/platypus_core/src/meta.rs`). |
| M5-SCN-13 | Integration | Editor smoke on a new project: File > New Scene, GameObject > 3D Object > Cube, Ctrl+S, Enter in the Save dialog writes `scenes/Untitled.scene.json` (with Cube, Main Camera, Directional Light, cameras saved with their own rect) and its `.meta`; a second run with the project's `startScene` opens it (`tools/platypus_build/tests/editor_smoke.rs`). |
| M5-PRJ-01 | Unit | `project_edit::set_key` replaces one top-level value in place: templates, unknown keys, key order and spacing stay (`crates/platypus_core/src/project_edit.rs`). |
| M5-PRJ-02 | Unit | A new key goes last with the file's indentation (or on the same line for a one-line object, or into an empty one); the result parses. |
| M5-PRJ-03 | Unit | `remove_key` takes the key with its comma and line (first, middle and last members); a missing key changes nothing; `get_key` gives the raw text; broken JSON and non-objects are refused. |
| M5-PRJ-04 | Unit | `Editor.projectFields` lists the settings as written (templates unexpanded, set or not, enum options); `setProjectField` writes only the changed keys (an empty choice removes the key) and refuses unknown settings, bad enum values, wrong types and an empty name; `removeProjectField` refuses `name` (`crates/platypus_engine_api/src/editor.rs`). |
| M5-PRJ-05 | Integration | Editor smoke: Edit > Project Settings, "7" typed into company: `project.json` gains `"company": "7"` last with everything else as written; the dialog's Undo puts the file back exactly (`tools/platypus_build/tests/editor_smoke.rs`). |
| M5-PRJ-06 | Unit | Dotted keys in `project_edit` (`display.width`, `layers.9`, `quality.default`): read, replaced in place, added inside the section in its own style or as a new section last, removed with an emptied section going too; refused inside a non-object. `Editor.setProjectField` takes numbers for `number` settings, refuses text there, and an empty layer name removes the key (`project_edit.rs`, `platypus_engine_api` `editor.rs`). |
| M5-PRJ-07 | Integration | Editor smoke: Project Settings scrolled to Display, Quality and Layers; width typed as 1600, Layer 8's name cleared and the default quality chosen in the picker: `project.json` changes in exactly those places (the emptied `layers` goes, `quality` is added last) with the rest as written (`editor_smoke.rs`). |
| M5-PRF-10 | Unit | `EditorScene.savePrefab` writes an object with its children and components as a `.prefab.json` (placed at the origin, assets in the file's table); `placePrefab` places copies at the root or under a parent, which remember their file (`prefab` in saved scenes); a prefab's `assets` table reaches its copies' loader; a missing file places nothing (`crates/platypus_scenes/src/editor_tests.rs`). |
| M5-PRF-11 | Integration | Editor smoke: Cube dragged from the Hierarchy onto the Project list is saved as `assets/Cube.prefab.json` (with its `.meta`); the file dragged onto the Hierarchy is placed; Ctrl+Z takes it away (`tools/platypus_build/tests/editor_smoke.rs`). |
| M5-DND-20 | Integration | Editor smoke: `assets/house.glb` dragged from the Project browser onto the Scene view is placed (status "Place house.glb") (`editor_smoke.rs`). |
| M5-DND-21 | Integration | Placement model: a drop meets the ground under the pointer, else lands a set distance along the ray; files are told apart by name (models incl. `.fbx`, prefabs, scenes); system models are imported into `assets/models` (`editor/test/placement.test.ts`). |
| M5-DND-22 | Integration | Editor smoke: `assets/house.glb` dragged from the Project browser over the Scene view shows a preview there (the view's pixels change); moved off the view and released over the Project list, the preview goes; dragged and dropped on the view, it is placed once (`editor_smoke.rs`). |
| M5-EDT-35 | Unit | `EditorScene.components` lists an object's registered and kept (opaque) components; `fields` gives typed fields with enum options and colours from the kind's schema (`platypus_kinds::register_fields`, written by `platypus_render_api/build.rs`); `setField` sets numbers, colours from a plain array, an old field's JSON (undo) and a kept component's data (saved so); `addComponent` / `removeComponent` / `componentKinds` (`crates/platypus_scenes/src/editor_tests.rs`). |
| M5-EDT-36 | Integration | Editor smoke: the Inspector of Point Light takes a typed intensity (status "Set Light.intensity", the field's pixels change), Ctrl+Z undoes it, Add Component > AudioSource on Cube (`tools/platypus_build/tests/editor_smoke.rs`). |
| M5-EDT-37 | Integration | Inspector model: numbers parsed and shown short, field names as labels, one vector part changed, a component found again by kind and place after a rebuild (`editor/test/inspector.test.ts`). |
| M5-EDT-41 | Integration | Editor smoke: the Console tab's close box closes it (the bottom panel's pixels change), View > Panels > Console opens it again, Edit > Preferences and Help > About open and close with Escape (`tools/platypus_build/tests/editor_smoke.rs`). |
| M5-EDT-42 | Integration | Dock model: `hasTab`; a closed panel opens again in the first group and is active; an open one is made active where it is (`editor/test/models.test.ts`). |
| M5-EDT-43 | Integration | Editor smoke: a dialog dims the Hierarchy behind it; Escape closes it and F2 on the Project list works again (focus given back); in New Folder, Tab three times wraps from the name past both buttons back to the name, where Enter makes the folder (`editor_smoke.rs`). |
| M5-EDT-44 | Unit | Menu keys in text fields (`menu.ts`): a field keeps typing, Delete, Backspace, Escape, Enter, arrows and Ctrl+A / C / V / X; Ctrl+Z / Y / S / N / O / D, Ctrl+Shift+S, F1 and Alt+F4 go to the menus (`editor/test/models.test.ts`). |
| M5-EDT-48 | Unit | Inspector references: an empty CameraFollow `target` is an editable `object` field (`refKind` GameObject) by its schema, a placeholder set through `setField` shows the target's name; Camera's `targetTexture` is an `asset` field (`Texture`) and `clearFlags` an enum from the hand-written schema; `assetFromFile` of an unknown kind is ""; AudioSource's `clip` schema is a `sound` (`crates/platypus_scenes/src/editor_tests.rs`); `Editor.layerNames()` puts the project's `layers` over the built-ins, 32 entries (`platypus_engine_api` `editor.rs`). |
| M5-EDT-49 | Unit | Inspector logic for several objects and references (`inspector.ts`): shared components by kind and place, mixed values and vector parts, the edited parts of a vector applied to each object's own; reference / sound JSON, asset files by kind, hex colours, HSV and the palette (`editor/test/inspector.test.ts`). |
| M5-EDT-50 | Integration | Editor smoke: two objects selected show their shared components; Position Y typed sets both ("Set Position of 2 objects"), a layer chosen in the picker sets both and Edit > Undo undoes it as one step; Point Light's swatch opens the colour picker and Enter sets the colour (`editor_smoke.rs`). |
| M5-EDT-46 | Unit | Tree drops (`tree.ts` `dropPlace`): before / after a row lands among its siblings at its index or the next, after an expanded parent goes first under it, on a row goes last under it, with the depth of the insertion line (`editor/test/models.test.ts`). |
| M5-EDT-47 | Integration | Editor smoke: Sphere dragged to the bottom quarter of Floor's row shows an insertion line under Floor; the drop makes it the root after Floor ("Move Sphere") and Ctrl+Z undoes it (`editor_smoke.rs`). |
| M5-EDT-45 | Integration | Editor smoke: with the Inspector's name field focused, Delete and Ctrl+A stay with the field (Cube isn't deleted), Ctrl+Z undoes the duplicate made before and Ctrl+S opens Save Scene As (`editor_smoke.rs`). |
| M5-EDT-31 | Integration | File dialog model: filters by extension (any case), folders always listed, only folders when picking one (`editor/test/file-dialog.test.ts`). |
| M5-EDT-32 | Integration | File dialog model: a saved name gets the filter's extension once (`level.json` → `level.scene.json`), trimmed; the stem for the name field. |
| M5-EDT-33 | Integration | File dialog model: typed paths, relative or from the root (`/`), with `.`, `..` and backslashes, become project paths; leaving the project or a drive gives none. |
| M5-EDT-34 | Integration | Editor smoke: File > Open Scene shows the file dialog (its filter), Escape closes it (`--bench-shots` pixels), the Project browser's New Folder asks for a name (`tools/platypus_build/tests/editor_smoke.rs`). |

## M9.b — AOT scripts (`tools/web_ui_ts` spike)

Run from `tools/`: `cargo test --workspace` (the build script compiles `sim.ts` with `web_ui_ts` and links the object into the test crate).

| ID | Kind | Description |
|---|---|---|
| M9-TS-01 | Integration | Port of `sim.test.ts` "a baked mask keeps the runs of walls and open floor" against the native code (`tools/platypus_ts_tests/tests/sim_port.rs`). |
| M9-TS-02 | Integration | Port: zombies spawn in single player. |
| M9-TS-03 | Integration | Port: a level's zombie budget grows by 3 to 5 each level (8..=10 at level 1). |
| M9-TS-04 | Integration | Port: a player moves 400 px a second with one key held. |
| M9-TS-05 | Integration | Port: a wall stops the player. |
| M9-TS-06 | Integration | Port: a press fires one pistol round and turns the aim toward the mouse. |
| M9-TS-07 | Integration | Port: holding fire with the pistol does not repeat. |
| M9-TS-08 | Integration | Port: an empty clip starts a reload that blocks shooting (and emits the `reload` event). |
| M9-TS-09 | Integration | Port: a hit takes health and scores 10; a kill scores 80 once the fade ends. |
| M9-TS-10 | Integration | Port: four zombie hits kill a player with 100 health, the score is floored at 0, game over clears the events. |
| M9-TS-11 | Integration | Port: the next level starts when the last zombie of this one dies. |
| M9-TS-12 | Integration | Port: touching an ammo powerup adds 320 rounds. |
| M9-TS-13 | Integration | Port: zombies speed up a little each level until level 3, then hold. |
| M9-TS-14 | Unit | `web_ui_ts` lowers a discriminated union of object types to one struct holding every variant's fields, with string-literal tags interned. |
| M9-TS-15 | Unit | Unsupported code is a compile error naming the line (`never`); `any` compiles (a dynamic value). |
| M9-TS-16 | Unit | Array-method callbacks are inlined (no closure call) and exported functions get `ts_` symbols in the object. |
| M9-TS-17 | Unit | `web_ui_rt`: arrays grow and keep values (17a), strings concat and compare (17b), `Uint8Array.fill` clamps (17c). |
| M9-TS-18 | Manual | `cargo run --release -p platypus_ts_tests --bin bench` (from `tools/`): QuickJS, bun and the native code run 10,000 steps of a busy state and print the same checksum; timings in `docs/research/platypus-ts-spike.md`. |
| M9-TS-19 | Manual | `cargo run --release -p platypus_ts_tests --bin sine_bench` (from `tools/`): the sine-circle curve (`bench/sine.ts`) in QuickJS with and without the `__platypus_op` crossing, bun and native code; one checksum for all.
| M9-TS-20 | Unit | `web_ui_rt` GC: unreachable objects are freed and their blocks handed out again. |
| M9-TS-21 | Unit | `web_ui_rt` GC: host roots and what they reach survive, also in stress mode; unrooted ones go. |
| M9-TS-22 | Unit | `web_ui_rt` GC: pointer arrays are traced and shadow-stack frame slots are roots; popping the frame frees what only it held. |
| M9-TS-23 | Integration | Collecting at every allocation (stress mode, freed memory poisoned) gives the same sim result as normal collection (`tools/platypus_ts_tests/tests/gc.rs`). |
| M9-TS-24 | Integration | A long run (8,000 steps) collects on its own, hands out far more than is alive, and live bytes and objects stay small afterwards. |
| M9-TS-25 | Integration | After 300 steps and a stress collection, the host-rooted state and what it reaches are still readable (no poison). |
| M9-TS-26 | Manual | `PLATYPUS_TS_GC=stress cargo test -p platypus_ts_tests --test engine sim_port`, and `PLATYPUS_TS_GC=stress cargo run --release -p platypus_ts_tests --bin bench 1500` / `--bin sine_bench 100`: the 13 ported tests pass and the checksums agree with QuickJS and bun with a collection at every allocation. |
| M9-TS-27 | Integration | A pointer read from a field and held as an argument while a later argument overwrites that field and allocates is not freed (`sum(h.item, replaceItem(h, 100))` = 105 as in JS; `bench/gap.ts`). Failed before the root analysis was tightened. |
| M9-TS-28 | Integration | A local reassigned while its old value waits as an argument is not freed (`sum(a, (a = fresh(100), fresh(1).v))` = 6 as in JS). Failed before the fix. |
| M9-TS-29 | Integration | A pointer waiting to be compared with `===` while the right side frees and reuses its object is not equal to the new object (`h.item === swapAndAlloc(h)` is false as in JS). Failed before comparisons rooted their operands. |
| M9-TS-30 | Integration | The zombie sim and `gap.ts` run interleaved in one heap with a collection at every allocation: their struct ids do not collide (`struct_base`). Crashed before. |
| M9-TS-31 | Unit | A collector does not mark objects of another thread's heap found through a shared global slot; the owner's next collection still traces them. Failed before headers carried a heap id. |
| M9-TS-32 | Unit | Array data counts toward the live size, so a heap with a large live array collects less often. |
| M9-TS-33 | Unit | Registering a different pointer map under a struct id already taken is refused; the same one again is fine. |
| M9-TS-34 | Integration | A closure and the function that made it share one variable (`counterDemo`, 33). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-35 | Integration | Closures from one function keep separate captured values (101011). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-36 | Integration | Two closures over one variable (`inc`, `get` fields of a counter object) see each other's writes; another counter is independent (7101). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-37 | Integration | A `for...of` variable is a new variable every iteration for closures (10409). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-38 | Integration | A `const` declared in a `while` body is new every iteration (211101). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-39 | Integration | Top-level functions work as values: passed, and as `xs.map(double)` next to an inlined arrow callback (42060608). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-40 | Integration | A closure can call itself through an annotated variable (720). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-41 | Integration | A closure over an object changes the object everyone holds (34). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-42 | Integration | A closure made in an inlined array callback captures the callback's parameter (332211). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-43 | Integration | An immediately called arrow works (42). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-44 | Integration | Closures held by the host keep their captured state, including an object, through collections and garbage churn, with a collection at every allocation. Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-45 | Integration | 20,000 short-lived arrays, cells and closures are collected. Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-46 | Integration | Closures are passed, returned and called through a call result while two fresh ones wait for each other (`compose(makeAdder(1), makeAdder(2))(10)` = 13). Runs normally, in stress GC mode and with collection off (`tests/closures.rs`). |
| M9-TS-47 | Integration | A module-level `let counter = 0` is changed by functions, an arrow function and a `forEach` callback, continues across calls and starts over after `ts_init` (19, 38, 0). Runs normally, in stress GC mode and with collection off (`tests/globals.rs`). |
| M9-TS-48 | Integration | A `let` global replaced by a call while its old value waits as an argument (`sum(current, swapCurrent(100))` = 101) is not freed. Fails if `let` globals are trusted like constants. Runs in all three GC modes (`tests/globals.rs`). |
| M9-TS-49 | Integration | A `let` global assigned inside a later argument, with an object literal and no call after it (`sum(current, (current = {v: 50}, {v: 7}.v))` = 8), keeps the old value alive. Runs in all three GC modes (`tests/globals.rs`). |
| M9-TS-50 | Integration | A global `Item | null` holds an object, then nothing (`remember`, `lastOr`, `forget`). Runs in all three GC modes (`tests/globals.rs`). |
| M9-TS-51 | Integration | A global `number | null` keeps the largest value seen (9). Runs in all three GC modes (`tests/globals.rs`). |
| M9-TS-52 | Integration | `let pending: Item | undefined;` and `let n: number | undefined;` without a value start as null and can be assigned. Runs in all three GC modes (`tests/globals.rs`). |
| M9-TS-53 | Integration | A closure stored in a global keeps what it captured (`handler = (n) => n * k + base`; 17), and the global's first value (`(n) => n`) is callable. Runs in all three GC modes (`tests/globals.rs`). |
| M9-TS-54 | Integration | A linked list reachable only from a module variable survives collections at every allocation (4950, then 4995). Runs in all three GC modes (`tests/globals.rs`). |
| M9-TS-55 | Unit | A `let` with a literal initialiser is a data slot written by the function, not folded away; a `const` literal is folded (`web_ui_ts/src/lib.rs`). |
| M9-TS-56 | Unit | Assigning a `const` (number or object) is an error naming the constant (`web_ui_ts/src/lib.rs`). |
| M9-TS-57 | Integration | `for (let i = 0; i < n; i++)` sums 0..n-1, and `continue` still runs the update clause (sum of odd numbers below 10 = 25). Runs normally, in stress GC mode and with collection off (`tests/loops.rs`). |
| M9-TS-58 | Integration | A `for` head with two declarators and a comma update, with no test, with no initialiser, or with no update (30, 8, 398). Runs in all three GC modes (`tests/loops.rs`). |
| M9-TS-59 | Integration | A `do...while` body runs once when the test starts false (111), and `continue` reaches its test (1206). Runs in all three GC modes (`tests/loops.rs`). |
| M9-TS-60 | Integration | `continue outer` and `break outer` reach the outer loop (15, 26). Runs in all three GC modes (`tests/loops.rs`). |
| M9-TS-61 | Integration | Labels on a `while`, a `for...of` and a plain block (600100, 100100, 2001, 2, 3). Runs in all three GC modes (`tests/loops.rs`). |
| M9-TS-62 | Integration | A captured `for` variable is a new binding every iteration (closures see 0, 1, 2) and a closure's change to it carries into the next iteration (12, 3). Runs in all three GC modes (`tests/loops.rs`). |
| M9-TS-63 | Integration | Objects allocated in the head, body and update of a `for` survive a collection at every allocation (5050). Runs in all three GC modes (`tests/loops.rs`). |
| M9-TS-64 | Integration | A switch on an enum value picks the case, the shared `case Left: case Right:` body and the default. Runs normally, in stress GC mode and with collection off (`tests/switches.rs`). |
| M9-TS-65 | Integration | Enum members are numbered (0, 1, 5, 6), refer to earlier members (`B = A << 1`) and fold to constants; functions take and return enum values. Runs in all three GC modes (`tests/switches.rs`). |
| M9-TS-66 | Integration | A switch falls through into the next clause and a `default` in the middle runs only when nothing matches, then falls into the following case. Runs in all three GC modes (`tests/switches.rs`). |
| M9-TS-67 | Integration | A switch on a string-literal union and on a string enum compares tags. Runs in all three GC modes (`tests/switches.rs`). |
| M9-TS-68 | Integration | `continue` in a switch reaches the loop, `break` leaves only the switch, no match and no default does nothing, `break label` leaves a labelled switch from a nested loop. Runs in all three GC modes (`tests/switches.rs`). |
| M9-TS-69 | Integration | A discriminant and case expressions that allocate are evaluated once and in order and survive a collection at every allocation; case blocks keep their own constants. Runs in all three GC modes (`tests/switches.rs`). |
| M9-TS-70 | Unit | Non-constant enum members, unknown members, a string member followed by a member without a value, `continue` outside a loop and `continue` to a non-loop label are errors with a reason (`web_ui_ts/src/lib.rs`). |
| M9-TS-71 | Integration | Object patterns rename (`{ x: ax }`), nest (`min: { x, y }`) and work as function parameters. Runs normally, in stress GC mode and with collection off (`tests/destructure.rs`). |
| M9-TS-72 | Integration | A pattern default replaces a missing (null) property and the value wins when present; the default may allocate (a call). Runs in all three GC modes (`tests/destructure.rs`). |
| M9-TS-73 | Integration | Array patterns skip holes and give a missing element its default (`[a, b, c = 5] = [1, 2]`). Runs in all three GC modes (`tests/destructure.rs`). |
| M9-TS-74 | Integration | `for (const { x, y } of items)`, `for (const [a, b] of rows)` and patterns as inlined callback parameters. Runs in all three GC modes (`tests/destructure.rs`). |
| M9-TS-75 | Integration | A closure takes a pattern parameter, and a closure captures a destructured variable (a cell: it sees later writes). Runs in all three GC modes (`tests/destructure.rs`). |
| M9-TS-76 | Integration | Patterns over freshly allocated objects and arrays inside a loop survive a collection at every allocation. Runs in all three GC modes (`tests/destructure.rs`). |
| M9-TS-77 | Integration | A missing argument takes the parameter's default, which may use earlier parameters (`hi = lo + 10`); several defaults can be left out together. Runs normally, in stress GC mode and with collection off (`tests/params.rs`). |
| M9-TS-78 | Integration | An optional parameter `y?: number` and `it?: Item` is null when left out. Runs in all three GC modes (`tests/params.rs`). |
| M9-TS-79 | Integration | Defaults that are object literals or calls that allocate (`n = make(3).v, m = n * 2`) are evaluated per call. Runs in all three GC modes (`tests/params.rs`). |
| M9-TS-80 | Integration | A rest parameter collects the remaining arguments, alone or after fixed and default parameters. Runs in all three GC modes (`tests/params.rs`). |
| M9-TS-81 | Integration | Spread in a call (into a rest parameter) and in array literals (`[...a, 3, ...a]`, arrays of objects). Runs in all three GC modes (`tests/params.rs`). |
| M9-TS-82 | Integration | `f(...a)` and `[...a]` give new arrays; writing to them leaves `a` alone. Runs in all three GC modes (`tests/params.rs`). |
| M9-TS-83 | Integration | Defaults, rest arrays and spreads that allocate, in a loop, survive a collection at every allocation. Runs in all three GC modes (`tests/params.rs`). |
| M9-TS-84 | Unit | Too few or too many arguments, and a spread into a fixed parameter, are errors (`web_ui_ts/src/lib.rs`). |
| M9-TS-85 | Integration | `Math.ceil` and `Math.trunc` agree with JS bit for bit, including `-0` (`ceil(-0.5)`, `trunc(-0.2)`). Runs normally, in stress GC mode and with collection off (`tests/mathlib.rs`). |
| M9-TS-86 | Integration | `Math.round` sends halves toward +Infinity, keeps `-0`, and `round(0.49999999999999994)` is 0. Runs in all three GC modes (`tests/mathlib.rs`). |
| M9-TS-87 | Integration | `Math.pow` and `**` follow JS for NaN, `1 ** Infinity`, `0 ** 0`, negative bases, right associativity. Runs in all three GC modes (`tests/mathlib.rs`). |
| M9-TS-88 | Integration | `Math.clz32`, `Math.fround` and unary `~` agree with JS. Runs in all three GC modes (`tests/mathlib.rs`). |
| M9-TS-89 | Integration | `tan asin acos atan exp log log2 log10 cbrt` and the `LN2`.. constants agree with JS to nine decimals. Runs in all three GC modes (`tests/mathlib.rs`). |
| M9-TS-90 | Integration | `??=`, `\|\|=`, `&&=`, `**=` assign only when needed, and an indexed target with a side effect is evaluated once. Runs in all three GC modes (`tests/mathlib.rs`). |
| M9-TS-91 | Integration | `Math.random()` stays in [0, 1) over 10,000 draws and repeats after the same seed. Runs in all three GC modes (`tests/mathlib.rs`). |
| M9-TS-92 | Integration | `pop` and `shift` return the element, or null on an empty array. Runs normally, in stress GC mode and with collection off (`tests/arraylib.rs`). |
| M9-TS-93 | Integration | `unshift` puts values in front and returns the new length. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-94 | Integration | `slice` with negative and out-of-range indexes, and `slice()` as a copy. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-95 | Integration | `splice` removes, inserts and replaces, with negative start and no count. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-96 | Integration | `concat` joins arrays and single values into a new array. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-97 | Integration | `reverse` is in place and returns the same array. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-98 | Integration | `sort` with a comparator orders numbers ascending and descending. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-99 | Integration | `sort` is stable for objects, and the comparator may allocate (found a merge buffer that was traced before it was initialised). Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-100 | Integration | 200 pseudo-random items sort into a stable order. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-101 | Integration | Sorting with a collection at every allocation, including a comparator that captures variables, loses nothing (`tests/arraylib.rs`). |
| M9-TS-102 | Integration | `fill` over a range and `new Array(5).fill(2)`. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-103 | Integration | `indexOf`, `lastIndexOf`, `findIndex` and `includes`, found and not found. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-104 | Integration | `at` counts negative indexes from the end. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-105 | Integration | `reduce` over numbers and objects, with index and initial value. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-106 | Integration | `xs.length = n` truncates. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-107 | Integration | `Array.from({ length }, fn)`, `Array.from(xs)` (a copy), `Array.of`, `Array.isArray`. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-108 | Integration | Array operations on arrays of objects in a loop (sort, splice, slice, concat, reverse, unshift, pop, reduce) survive a collection at every allocation. Runs in all three GC modes (`tests/arraylib.rs`). |
| M9-TS-109 | Unit | `sort` keeps its merge buffer alive while the comparator collects: with the roots removed the elements come back poisoned (`web_ui_rt/src/lib.rs`). |
| M9-TS-110 | Unit | `sort()` without a comparator and `pop` over booleans are errors with a reason; `reduce` without an initial value compiles (since M9-TS-3386) (`web_ui_ts/src/lib.rs`). |
| M9-TS-111 | Integration | A class with a constructor, methods, a getter and statics (`new Vec2(3, 4).add(Vec2.of(1, 2)).scale(2)`, `length`, a static counter, `static readonly zero`) computes like JS. Runs normally, in stress GC mode and with collection off (`tests/classes.rs`). |
| M9-TS-112 | Integration | Constructor parameters take their defaults (`new Vec2()`, `new Vec2(7)`). Runs in all three GC modes (`tests/classes.rs`). |
| M9-TS-113 | Integration | Private fields and methods (`#count`, `#bump`), a getter/setter pair, chaining by returning `this`, `this` captured by an arrow function and used in an inlined callback, an optional field starting undefined. Runs in all three GC modes (`tests/classes.rs`). |
| M9-TS-114 | Integration | Objects linked through class fields (a stack of cells) survive collections. Runs in all three GC modes (`tests/classes.rs`). |
| M9-TS-115 | Integration | Constructors run parameter properties, then field initialisers in order (`b = this.a + 1`), then the body; a bare `return` returns the object. Runs in all three GC modes (`tests/classes.rs`). |
| M9-TS-116 | Integration | A method receiver waiting for its arguments is not freed: `h.item.plus(swap(h))` gets the old `this` (5 + 1). Fails when field reads are trusted as stable. Runs in all three GC modes (`tests/classes.rs`). |
| M9-TS-117 | Integration | Two names for one object, and `===` as identity. Runs in all three GC modes (`tests/classes.rs`). |
| M9-TS-118 | Integration | Methods, constructors and a stack in a loop survive a collection at every allocation. Runs in all three GC modes (`tests/classes.rs`). |
| M9-TS-119 | Unit | `extends`, decorators, a method used as a value, a field without a type and `this` outside a method are errors that say what is missing (`web_ui_ts/src/lib.rs`). |
| M9-TS-120 | Integration | A call on a base-class variable runs the subclass's method (areas of a Rect, Square, Circle and Tri held as `Shape`). Runs normally, in stress GC mode and with collection off (`tests/inherit.rs`). |
| M9-TS-121 | Integration | `this` dispatches on the real class inside a base-class method (`describe()` calls `this.area()`). Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-122 | Integration | Getters can be overridden and are dispatched too. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-123 | Integration | `super.area()` calls the base implementation; a base-typed variable still gets the override. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-124 | Integration | `instanceof` is true for the class and its subclasses and false for null. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-125 | Integration | A member only a subclass has is usable after `instanceof` narrowing or `as`. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-126 | Integration | Subclass objects flow through variables, arrays and conditionals as their base class. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-127 | Integration | A subclass constructor assigns after `super(...)` returns. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-128 | Integration | A field a subclass declares again is the same slot and its initialiser wins. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-129 | Integration | A base constructor calling an overridden method reaches the subclass's version. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-130 | Integration | A derived class without a constructor forwards its parameters, then runs its initialisers. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-131 | Integration | An override calls `super` through a recursive structure. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-132 | Integration | A static counter in the base class counts every subclass construction. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-133 | Integration | Virtual calls, `instanceof` and subclass arrays under allocation pressure survive a collection at every allocation (`tests/inherit.rs`). |
| M9-TS-134 | Unit | Instantiating an abstract class, a subclass declared before its base, a field that changes type in a subclass, and `instanceof` on a non-class are errors that say so (`web_ui_ts/src/lib.rs`). |
| M9-TS-135 | Integration | A virtual call's receiver waiting for its arguments is not freed (`h.s.scaled(swapShape(h))` = 3). Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-136 | Integration | A call that returns nothing and needs a default filled in still runs (it was skipped when its value was void). Runs in all three GC modes (`tests/params.rs`). |
| M9-TS-137 | Integration | Methods as values (`g.twice`, `xs.map(this.twice)`) and an arrow-function field that captures `this`. Runs normally, in stress GC mode and with collection off (`tests/classes.rs`). |
| M9-TS-138 | Integration | A method taken as a value from a base-typed variable still dispatches on the real class. Runs in all three GC modes (`tests/inherit.rs`). |
| M9-TS-139 | Integration | The `@property` table lists only the marked fields, in declaration order with the base class's first, with byte offsets and type names (`PROPS_Player`, `PROPS_Hero`). Not GC-dependent (`tests/props.rs`). |
| M9-TS-140 | Integration | A host writes properties through the table (a number, a boolean, a subclass's own through its table and a base property through the base table) and the compiled code sees the new values; run with a collection at every allocation (`tests/props.rs`). |
| M9-TS-142 | Integration | A script calls engine functions through `#[ts_api]` shims with the engine's number types (f64, i32 clamp, u32 and bool); fractional numbers truncate toward zero at an i32 parameter. Runs normally, in stress GC mode and with collection off (`tests/engine.rs`). |
| M9-TS-143 | Integration | f32 arguments narrow and f32 results widen at the call (`Demo.half(0.1)` equals `(0.1f32 * 0.5f32) as f64`). Runs in all three GC modes (`tests/engine.rs`). |
| M9-TS-144 | Integration | Handles are plain ids: `===` compares them, a destroyed entity's id misses even when its slot is reused, and an engine function can answer for a stale id. Runs in all three GC modes (`tests/engine.rs`). |
| M9-TS-145 | Integration | A handle lives in objects, arrays, nullable variables and closure cells without being traced, between allocations that collect at every step (`handle !== 0` is the null test). Runs in all three GC modes (`tests/engine.rs`). |
| M9-TS-146 | Unit | Calls of the engine API are checked against the manifest: an unknown function, a wrong argument count and a malformed manifest are errors; each symbol is declared once (`web_ui_ts/src/lib.rs`). |
| M9-TS-147 | Integration | A value class is an object in the script, passed to the engine as scalars and coming back as a new object; its fields are f32-rounded. Runs normally, in stress GC mode and with collection off (`tests/engine.rs`). |
| M9-TS-148 | Integration | A value stored in the engine next to a handle reads back (`tests/engine.rs`). |
| M9-TS-149 | Integration | Dozens of short-lived vectors survive a collection at every allocation (`tests/engine.rs`). |
| M9-TS-150 | Unit | Value classes of the manifest are checked: flattened parameters, an out pointer for a result, wrong constructor arity, a number where a value is expected (`web_ui_ts/src/lib.rs`). |
| M9-TS-151 | Integration | Compiled code builds, parents, moves and destroys a hierarchy in the real `platypus_scene::Scene`. Runs normally, in stress GC mode and with collection off (`tests/scene.rs`). |
| M9-TS-152 | Integration | A per-frame update loop moves an object round a circle through the `Scene` API (`tests/scene.rs`). |
| M9-TS-153 | Integration | Stale object handles miss even when the slot is reused (`tests/scene.rs`). |
| M9-TS-154 | Integration | A `Quaternion` value goes in and comes back normalised (`tests/scene.rs`). |
| M9-TS-155 | Integration | Thirty objects and their handles in an array survive a collection at every allocation (`tests/scene.rs`). |
| M9-TS-156 | Integration | A hierarchy built and moved with handle classes (`child.transform.setParent(..)`, `transform.localPosition = new Vector3(..)`, `go.destroy()`) in the real scene (`tests/scene.rs`). |
| M9-TS-157 | Integration | Boolean, number and handle properties and a method of `GameObject`, and the `transform.gameObject` round trip (`tests/scene.rs`). |
| M9-TS-158 | Integration | An update loop moves an object through `transform.position` (`tests/scene.rs`). |
| M9-TS-159 | Integration | `Vector3` methods and getters (`add`, `scale`, `dot`, `cross`, `lerp`, `distance`, `magnitude`, `normalized`) compile to direct calls, chained on call results (`tests/scene.rs`). |
| M9-TS-160 | Integration | `Quaternion` `rotate`, `mul` and `inverse` (`tests/scene.rs`). |
| M9-TS-161 | Integration | A vector kept across the allocations of a loop of method calls survives collection at every allocation (`tests/scene.rs`). |
| M9-TS-162 | Unit | A string's `length` counts UTF-16 units (accents, CJK, a pair is 2, a lone surrogate 1) (`web_ui_rt/src/string.rs`). |
| M9-TS-163 | Unit | Both units of a surrogate pair are reachable by index; `codePointAt` on the low half is the lone surrogate (`string.rs`). |
| M9-TS-164 | Unit | Slicing through a pair leaves lone surrogates (WTF-8) that rejoin into the original on concatenation (`string.rs`). |
| M9-TS-165 | Unit | Ordering is by UTF-16 code unit, not code point (an emoji sorts before U+FF21) (`string.rs`). |
| M9-TS-166 | Unit | Search converts between byte offsets and unit indices; a lone low surrogate is found inside a pair (`string.rs`). |
| M9-TS-167 | Unit | A forward and a backward scan of a long non-ASCII string through the cursor are correct (`string.rs`). |
| M9-TS-168 | Differential | `length`, `charCodeAt`, `codePointAt`, `charAt` at every index of a 24-string corpus (ASCII, accents, CJK, astral, lone surrogates) equal what bun answers (`web_ui_rt/tests/strings.rs`, expected data from `tests/gen_strings.ts`). |
| M9-TS-169 | Differential | `slice` and `substring` for every index pair equal bun's (`tests/strings.rs`). |
| M9-TS-170 | Differential | Equality, `<` ordering and concatenation (rejoining split pairs) over every pair of strings equal bun's (`tests/strings.rs`). |
| M9-TS-171 | Differential | `indexOf`, `lastIndexOf`, `includes`, `startsWith`, `endsWith` with every position over every pair equal bun's (`tests/strings.rs`). |
| M9-TS-172 | Unit | A string is one collectable object: an unrooted one is freed, a rooted one survives (`string.rs`). |
| M9-TS-173 | Differential | `trim`, `trimStart`, `trimEnd`, `toUpperCase`, `toLowerCase` (special casing, final sigma) over a corpus with Unicode white space, accents and lone surrogates equal bun's (`web_ui_rt/tests/strings_more.rs`). |
| M9-TS-174 | Differential | `at`, `repeat`, `padStart`, `padEnd` (fillers cut inside a pair) equal bun's (`tests/strings_more.rs`). |
| M9-TS-175 | Differential | `split` (empty, one-unit, multi-unit and lone-surrogate separators) and `join` (rejoining split pairs) equal bun's (`tests/strings_more.rs`). |
| M9-TS-176 | Differential | `String(x)`, `toFixed(0..6)` (ties round up on the exact value) and `toString(radix)` equal bun's (`tests/strings_more.rs`). |
| M9-TS-177 | Differential | `Number(s)`, `parseFloat(s)` and `parseInt(s, radix)` equal bun's over hex/binary/octal, signs, exponents, white space, trailing text and bad radixes (`tests/strings_more.rs`). |
| M9-TS-178 | Integration | Compiled string code (`length`, comparison by code unit, search, `switch`, truthiness, parsing, a loop over `charCodeAt`) returns what bun returns, in the normal, stress and collection-off modes (`platypus_ts_tests/tests/strings.rs`, `bench/strings.ts`, expected data from `bench/gen_strings_expected.ts`). |
| M9-TS-179 | Integration | `+`, `+=` with numbers/booleans/null, template literals, method chains, padding, `fromCharCode`, `toFixed`, `toString(16)`, `split`/`join` and nested temporaries equal bun's (`tests/strings.rs`). |
| M9-TS-180 | Integration | Strings in arrays (`includes`, `indexOf`, `sort` with a comparator), object fields, `string \| null` and string-literal unions mixed with `string` equal bun's (`tests/strings.rs`). |
| M9-TS-181 | Integration | Three hundred strings made in a loop survive a collection at every allocation (`tests/strings.rs`). |
| M9-TS-182 | Unit | Unsupported string methods (`localeCompare`, `normalize`, `replace`) and a literal with a lone surrogate are compile errors with a reason (`web_ui_ts/src/lib.rs`). |
| M9-TS-183 | Integration | `GameObject.name` set and read, and `GameObject.find(name)`, through the real scene: strings in as script strings and out as new ones (`platypus_ts_tests/tests/scene.rs`). |
| M9-TS-184 | Integration | A name with accents and an emoji round-trips; a lone surrogate reaches the engine as U+FFFD (`tests/scene.rs`). |
| M9-TS-185 | Integration | Thirty names made, read back and found survive a collection at every allocation (`tests/scene.rs`). |
| M9-TS-186 | Integration | `ts_api::ScriptStr` has the layout of the runtime's `Str` (`tests/scene.rs`). |
| M9-TS-187 | Integration | `throw` in a callee and `catch` in the caller: message, name, `toString`, a subclass with its own field, `instanceof` to tell the classes apart, equal to bun (`platypus_ts_tests/tests/errors.rs`, `bench/errors.ts`, expected data from `bench/gen_errors_expected.ts`). |
| M9-TS-188 | Integration | An exception unwinds through six frames holding strings, is rethrown wrapped, and leaves an inlined array callback and a closure (`tests/errors.rs`). |
| M9-TS-189 | Integration | `continue` and `break` inside `catch`, and two hundred throws and catches with a collection at every allocation (`tests/errors.rs`). |
| M9-TS-190 | Integration | An uncaught exception leaves the exported function with the exception pending; the host takes the error object (`tests/errors.rs`). |
| M9-TS-191 | Unit | Only functions that can throw are checked after a call; callers of non-throwing code pay nothing (`web_ui_ts/src/lib.rs`). |
| M9-TS-192 | Unit | `throw` of a non-Error compiles (a dynamic value); a `try` with neither `catch` nor `finally` is an error (`web_ui_ts/src/lib.rs`). |
| M9-TS-193 | Integration | `finally` runs once on a normal exit, after `catch`, and on `return`, in nested order, and while an exception propagates (`tests/errors.rs`). |
| M9-TS-194 | Integration | `break`, `continue`, `continue label` and `return` pass through `finally`; a `return` in `finally` replaces the one in `try` (`tests/errors.rs`). |
| M9-TS-195 | Integration | Runtime errors (`repeat(-1)`, `toFixed(101)`, `toString(37)`, `fromCodePoint(-1)`) are catchable `RangeError`s with bun's messages (`tests/errors.rs`). |
| M9-TS-196 | Integration | An uncaught runtime error reaches the host as a pending `RangeError` (`tests/errors.rs`). |
| M9-TS-197 | Unit | A throwing function nothing reaches does not make closure calls checked (`web_ui_ts/src/lib.rs`). |
| M9-TS-198 | Integration | A `break` inside an array callback inlined into a `try ... finally` stays inside the callback (`platypus_ts_tests/tests/errors.rs`). |
| M9-TS-199 | Integration | `typeof` of numbers, strings, booleans, functions, objects, arrays, a missing value and an undeclared name, and `typeof x === "..."` comparisons equal bun's (`platypus_ts_tests/tests/stdlib.rs`, `bench/stdlib.ts`, expected data from `bench/gen_stdlib_expected.ts`). |
| M9-TS-200 | Integration | `Number.isInteger/isNaN/isFinite/isSafeInteger`, global `isNaN`/`isFinite`, the number constants, `Number.parseFloat/parseInt` equal bun's (`tests/stdlib.rs`). |
| M9-TS-201 | Integration | `Math.sinh cosh tanh asinh acosh atanh expm1 log1p` equal bun's to ten decimals (`tests/stdlib.rs`). |
| M9-TS-202 | Integration | `toSorted`, `toReversed`, `findLast`, `findLastIndex`, `reduceRight`, `flat`, `flatMap`, the default `sort()` of numbers and strings, and `entries()`/`keys()`/`values()` in `for...of` equal bun's (`tests/stdlib.rs`). |
| M9-TS-203 | Integration | `console.log/warn/error` join their arguments with spaces and reach the host's console hook with the level (`tests/stdlib.rs`). |
| M9-TS-204 | Integration | `Object.keys/values/entries/assign/freeze/hasOwn`, `in`, object spread (new fields, source order) and rest, and array rest equal bun's (`tests/stdlib.rs`). |
| M9-TS-205 | Unit | `Object.entries` outside `for...of`, `Object.values` over mixed types, `in` with a computed key and `console.log` of an object are compile errors with a reason (`web_ui_ts/src/lib.rs`). |
| M9-TS-206 | Unit | `Map` numbers follow SameValueZero (`NaN` is a key, `-0` is `0`) and keep insertion order (`web_ui_rt/src/map.rs`). |
| M9-TS-207 | Unit | A map iterator (sequence-number cursor) survives deletes, adds and table rebuilds (`map.rs`). |
| M9-TS-208 | Unit | A map is one collectable object that keeps its keys and values alive; string keys compare by content (`map.rs`). |
| M9-TS-209 | Integration | `Map<string, number>`: `set` chained, `get`, `has`, `delete`, `size`, `clear`, `keys()`/`values()`, `for...of`, `forEach`, equal to bun (`platypus_ts_tests/tests/collections.rs`, `bench/collections.ts`, expected data from `bench/gen_collections_expected.ts`). |
| M9-TS-210 | Integration | Number keys (SameValueZero) and object keys (identity) equal bun's (`tests/collections.rs`). |
| M9-TS-211 | Integration | `Set`: from an array, `add`, `has`, `delete`, spread, `Array.from`, `for...of`, `forEach`, element type inferred, equal to bun's (`tests/collections.rs`). |
| M9-TS-212 | Integration | Iteration is live: deleted-before-reached entries are skipped, added entries are visited, the table rebuilds under the loop (`tests/collections.rs`). |
| M9-TS-213 | Integration | Two thousand string keys with deletes and adds under a collection at every allocation, and `WeakMap`/`WeakSet` (`tests/collections.rs`). |
| M9-TS-214 | Unit | Collections without a type, `entries()` outside `for...of`, `Map.get` over booleans and a `Map` as a key are compile errors with a reason (`web_ui_ts/src/lib.rs`). |
| M9-TS-215 | Integration | `JSON.stringify` of objects, arrays, escapes, lone surrogates, `NaN`/`-0`/exponents, booleans, empty collections, with and without indentation equals bun's (`platypus_ts_tests/tests/json.rs`, `bench/json.ts`, expected data from `bench/gen_json_expected.ts`). |
| M9-TS-216 | Integration | Optional fields are left out when absent, `T \| null` prints `null`, a subclass instance prints its own fields (`tests/json.rs`). |
| M9-TS-217 | Integration | `JSON.parse` into typed objects (unknown fields skipped, surrogate pairs from escapes, optional fields), arrays, nullable numbers and literal unions, and back through `stringify`, equals bun's (`tests/json.rs`). |
| M9-TS-218 | Integration | Sixty-seven malformed texts raise a `SyntaxError` with bun's text (`tests/json.rs`). |
| M9-TS-219 | Integration | Three hundred objects stringified, parsed and stringified again under a collection at every allocation (`tests/json.rs`). |
| M9-TS-220 | Integration | A shape mismatch is a `TypeError`, and a syntax error anywhere wins over it (`tests/json.rs`). |
| M9-TS-221 | Unit | `JSON.parse` without a type is a dynamic parse; a reviver, `stringify` with a replacer and of a function are compile errors with a reason (`web_ui_ts/src/lib.rs`). |
| M9-TS-222 | Integration | `exec` and `test`: the match object (`m[0]`, groups, `index`, `length`, `input`), a miss, `source`, `flags`, `global` equal bun's (`platypus_ts_tests/tests/regexp.rs`, `bench/regexp.ts`, expected data from `bench/gen_regexp_expected.ts`). |
| M9-TS-223 | Integration | A `g` regex steps through a string with `lastIndex`; a miss resets it (`tests/regexp.rs`). |
| M9-TS-224 | Integration | Named groups (`m.groups.year`), a missing name, no `groups` without named groups (`tests/regexp.rs`). |
| M9-TS-225 | Integration | The flags `m s i y` change matching as in JavaScript (`tests/regexp.rs`). |
| M9-TS-226 | Integration | Unicode: `u` matches a surrogate pair as one character, indices count UTF-16 units, property escapes and code point escapes (`tests/regexp.rs`). |
| M9-TS-227 | Integration | Lookbehind, backreferences, alternation, lazy quantifiers, negated classes, word boundaries (`tests/regexp.rs`). |
| M9-TS-228 | Integration | `new RegExp(str, flags)`, `RegExp(..)`, copying with new flags, canonical flag order, `source` escaping `/`, `String(re)` (`tests/regexp.rs`). |
| M9-TS-229 | Integration | Bad patterns and flags are `SyntaxError`s with JavaScriptCore's text (`tests/regexp.rs`). |
| M9-TS-230 | Integration | A match object works as an array: destructuring, spread, `for...of`, `map` (`tests/regexp.rs`). |
| M9-TS-231 | Unit | An invalid regex literal is a compile error with the engine's message (`web_ui_ts/src/lib.rs`). |
| M9-TS-232 | Integration | `search` with a regex or a string (UTF-16 index) equals bun's (`platypus_ts_tests/tests/regexp2.rs`, `bench/regexp2.ts`, expected data from `bench/gen_regexp2_expected.ts`). |
| M9-TS-233 | Integration | `match`: a plain regex gives the match object, a `g` regex the texts of all matches (`lastIndex` reset), a string pattern is a regex (`tests/regexp2.rs`). |
| M9-TS-234 | Integration | `matchAll` steps over every match, past empty matches; a non-global regex is bun's `TypeError` (`tests/regexp2.rs`). |
| M9-TS-235 | Integration | `replace` / `replaceAll` with string patterns (matched literally) and `$` patterns; `replaceAll` with a non-global regex is bun's `TypeError` (`tests/regexp2.rs`). |
| M9-TS-236 | Integration | `replace` with a regex: `$1 $01 $10 $& $` $' $<name> $$`, global and first-only, empty matches, non-ASCII text (`tests/regexp2.rs`). |
| M9-TS-237 | Integration | `replace` with a function: match, groups, offset, string and the named-groups object; a `const` regex keeps its `lastIndex` (`tests/regexp2.rs`). |
| M9-TS-238 | Integration | `split` with a regex (captures included, limit, empty input, empty pattern, `u` flag) and a string with a limit (`tests/regexp2.rs`). |
| M9-TS-239 | Unit | A replacement function with more than the match as a parameter needs a regex whose groups are known; too many parameters is a compile error (`web_ui_ts/src/lib.rs`). |
| M9-TS-240 | Integration | Local and UTC fields of nine instants (epoch, DST, year -1, the extremes) equal bun's in five time zones (`platypus_ts_tests/tests/date.rs`, `bench/date.ts`, expected data from `bench/gen_date_expected.ts`). |
| M9-TS-241 | Integration | `Date.UTC` with overflowing and fractional parts, two-digit years and the range edges (`tests/date.rs`). |
| M9-TS-242 | Integration | `new Date(y, m, ...)` in local time, including a clock set forward or back and years far from now (`tests/date.rs`). |
| M9-TS-243 | Integration | `new Date(ms)`, `(string)`, `(date)`, NaN and out-of-range values (`tests/date.rs`). |
| M9-TS-244 | Integration | Every `set*` method in local time and UTC: overflow, optional extra arguments, an invalid date, `setTime` (`tests/date.rs`). |
| M9-TS-245 | Integration | `toISOString` (expanded years) and `toJSON`, and the `RangeError` text for an invalid date (`tests/date.rs`). |
| M9-TS-246 | Integration | `toUTCString`, `toGMTString` and `toDateString` including negative and five-digit years and an invalid date (`tests/date.rs`). |
| M9-TS-247 | Integration | `Date.parse` of 34 ISO-form strings: date only is UTC, date-time is local, offsets, `24:00`, expanded years, bad input (`tests/date.rs`). |
| M9-TS-248 | Integration | `Date.parse` of 42 other forms: month names, slashes, AM/PM, zone names and offsets, two-digit years, bad input (`tests/date.rs`). |
| M9-TS-249 | Integration | A date in arithmetic and comparison: `b - a`, `+a`, `Number(a)`, `<`, `===` is identity (`tests/date.rs`). |
| M9-TS-250 | Integration | `getTimezoneOffset` over DST changes, old local mean time and the range edges (`tests/date.rs`). |
| M9-TS-251 | Integration | `Date.now()` and `new Date()` give the current time (`tests/date.rs`). |
| M9-TS-252 | Integration | Time clipping at +-8.64e15 and truncation of fractions (`tests/date.rs`). |
| M9-TS-253 | Unit | `toLocaleString`, `toLocaleDateString` and `toLocaleTimeString` are compile errors that point to Intl (`web_ui_ts/src/lib.rs`). |
| M9-TS-254 | Integration | `localeCompare` with default and explicit locales (de, sv, tr, a locale list) equals bun's (`platypus_ts_tests/tests/intl.rs`, `bench/intl.ts`, expected data from `bench/gen_intl_expected.ts`). |
| M9-TS-255 | Integration | `localeCompare` options: `sensitivity`, `numeric`, `caseFirst`, `ignorePunctuation`, `usage` (`tests/intl.rs`). |
| M9-TS-256 | Integration | An invalid language tag or option value is a `RangeError` with JavaScriptCore's text (`tests/intl.rs`). |
| M9-TS-257 | Integration | `normalize` NFC, NFD, NFKC, NFKD, Hangul, and a lone surrogate left alone (`tests/intl.rs`). |
| M9-TS-258 | Integration | A bad normalization form is bun's `RangeError` (`tests/intl.rs`). |
| M9-TS-259 | Integration | `toLocaleUpperCase` / `toLocaleLowerCase` with tr, az, lt, el, de, special casing (`tests/intl.rs`). |
| M9-TS-260 | Integration | `array.sort(collator.compare)` for en, de numeric, sv, ja, zh and case/sensitivity options gives bun's order (`tests/intl.rs`). |
| M9-TS-261 | Integration | `new Intl.Collator().compare(a, b)` results (`tests/intl.rs`). |
| M9-TS-262 | Integration | `new Intl.Collator` with a bad tag or option is bun's `RangeError` (`tests/intl.rs`). |
| M9-TS-263 | Unit | Intl options that are not literals, and `resolvedOptions`, are compile errors (`web_ui_ts/src/lib.rs`). |
| M9-TS-264 | Integration | Decimal locales: `toLocaleString` for 15 locales (grouping, decimal marks, Indian grouping, Arabic digits, minus signs, NaN and infinity) equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-265 | Integration | Fraction digits: `minimumFractionDigits`, `maximumFractionDigits`, `minimumIntegerDigits` and their defaults equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-266 | Integration | Significant digits: `minimumSignificantDigits` / `maximumSignificantDigits` equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-267 | Integration | Percent and sign display: `style: percent` in three locales, `signDisplay` (auto, never, always, exceptZero, negative), NaN and infinity equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-268 | Integration | Currency: `style: currency` in ten locale/currency pairs (symbols, placement, currency digits, rounding) equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-269 | Integration | Currency display: `currencyDisplay` code/name/narrowSymbol, `currencySign: accounting`, lower-case codes, fraction overrides equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-270 | Integration | Compact: `notation: compact` short and long in en, de, ja, fr, en-IN, with carry into the next unit equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-271 | Integration | Scientific: `notation: scientific` and `engineering` equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-272 | Integration | Grouping: `useGrouping` false/true/min2 and locales that group from five digits equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-273 | Integration | Rounding: all nine `roundingMode`s and `trailingZeroDisplay` equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-274 | Integration | Format object: `new Intl.NumberFormat(..).format`, also as a detached function and as a `map` callback equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-275 | Integration | Errors: bad `style`, `currency`, `currencyDisplay`, `notation`, `signDisplay`, digit ranges and tags are bun's `RangeError`/`TypeError` text equals bun's (`platypus_ts_tests/tests/numfmt.rs`, `bench/numfmt.ts`). |
| M9-TS-276 | Integration | `toString`, `toTimeString`, `String(date)`, template strings and `date + x` give bun's text, including the zone name ("Eastern Daylight Time"), old dates, the range edges and an invalid date, in five zones (`tests/date.rs`). |
| M9-TS-277 | Integration | Date and time with a locale and no options: `toLocaleString`, `toLocaleDateString`, `toLocaleTimeString` for 15 locales equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-278 | Integration | `dateStyle` full, long, medium, short: in 15 locales (all but the columns listed in `docs/differences.md`) equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-279 | Integration | `timeStyle`: full, long, medium, short in 15 locales with zone names equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-280 | Integration | `dateStyle` with `timeStyle`: five locales equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-281 | Integration | Component options: year, month, day, weekday, hour, minute, second, `hour12`, `hourCycle`, `fractionalSecondDigits` in en-US, en-GB, de, fr, ja equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-282 | Integration | `timeZoneName`: short, long, shortOffset, longOffset, shortGeneric, longGeneric equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-283 | Integration | `timeZone` option: UTC, Tokyo, Los Angeles, Lord Howe, Kiritimati equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-284 | Integration | `Intl.DateTimeFormat.format`: also detached and as a `map` callback equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-285 | Integration | An invalid date: `toLocale*String` gives `Invalid Date`, `format` throws bun's `RangeError` equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-286 | Integration | Errors: bad option values, `dateStyle` with other options, a style the entry point does not allow, bad zone, bad tag: bun's text equal bun's in five time zones (`platypus_ts_tests/tests/datefmt.rs`, `bench/datefmt.ts`, made by `bench/gen_datefmt_program.py`). |
| M9-TS-287 | Integration | `encodeURIComponent` / `encodeURI` of ASCII, reserved characters, accents, euro, emoji and control characters equal bun's (`platypus_ts_tests/tests/uri.rs`, `bench/uri.ts`). |
| M9-TS-288 | Integration | `decodeURIComponent` / `decodeURI` (which keeps escapes of reserved characters, upper and lower case hex) equal bun's (`tests/uri.rs`). |
| M9-TS-289 | Integration | Encode then decode returns the text, for several scripts and emoji (`tests/uri.rs`). |
| M9-TS-290 | Integration | A lone surrogate, a bad or truncated escape, an overlong, surrogate or too-large UTF-8 sequence are `URIError`s with JavaScriptCore's text and class (`tests/uri.rs`). |
| M9-TS-291 | Integration | `escape` / `unescape` equal bun's (`tests/uri.rs`). |
| M9-TS-292 | Integration | `new Error(message, { cause })` chains, `cause` absent is null (`platypus_ts_tests/tests/errors2.rs`, `bench/errors2.ts`). |
| M9-TS-293 | Integration | `cause` set in a `catch`, `instanceof` on it (`tests/errors2.rs`). |
| M9-TS-294 | Integration | `AggregateError`: `errors`, `name`, message, `cause`, `instanceof` equal bun's (`tests/errors2.rs`). |
| M9-TS-295 | Integration | A thrown `AggregateError` is caught and read (`tests/errors2.rs`). |
| M9-TS-296 | Integration | `Intl.PluralRules` cardinal categories for 28 numbers in 20 locales (zero, one, two, few, many, other) equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-297 | Integration | `Intl.PluralRules` ordinal categories in 8 locales equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-298 | Integration | `PluralRules` with `minimumFractionDigits` / `maximumFractionDigits`, NaN and infinity equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-299 | Integration | `PluralRules` bad type and bad tag give bun's `RangeError` text equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-300 | Integration | `Intl.ListFormat` conjunction, long/short/narrow, 17 locales, lists of 0 to 4 equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-301 | Integration | `Intl.ListFormat` disjunction equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-302 | Integration | `Intl.ListFormat` unit equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-303 | Integration | `ListFormat` default options equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-304 | Integration | `ListFormat` bad style, type and tag equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-305 | Integration | `Intl.RelativeTimeFormat` numeric always, long: 17 locales, 8 units, 9 values equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-306 | Integration | `RelativeTimeFormat` numeric always, narrow equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-307 | Integration | `RelativeTimeFormat` numeric always, short equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-308 | Integration | `RelativeTimeFormat` numeric auto (yesterday, tomorrow, this year), long equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-309 | Integration | `RelativeTimeFormat` numeric auto, narrow equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-310 | Integration | `RelativeTimeFormat` numeric auto, short equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-311 | Integration | `RelativeTimeFormat` accepts plural unit names and `-0` equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-312 | Integration | `RelativeTimeFormat` bad unit, NaN, infinity, bad options and tag equal bun's (`platypus_ts_tests/tests/intl4.rs`, `bench/intl4.ts`, made by `bench/gen_intl4_program.py`). |
| M9-TS-313..317 | Integration | `Int8Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-318..322 | Integration | `Uint8Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-323..327 | Integration | `Uint8ClampedArray`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-328..332 | Integration | `Int16Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-333..337 | Integration | `Uint16Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-338..342 | Integration | `Int32Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-343..347 | Integration | `Uint32Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-348..352 | Integration | `Float32Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-353..357 | Integration | `Float64Array`: stores of 28 awkward numbers (wrapping, clamping, rounding, NaN, infinities), constructors (length, `number[]`, other typed arrays, `from`), `forEach/map/filter/slice/reduce/indexOf/includes/find/some/every/at/join`, `fill/set/sort/reverse/toSorted/toReversed`, `for...of`, spread and out-of-range writes equal bun's (`platypus_ts_tests/tests/typed.rs`, `bench/typed.ts`, made by `bench/gen_typed_program.py`). |
| M9-TS-358 | Integration | `set` out of range or with a negative offset is bun's `RangeError` text (`tests/typed.rs`). |
| M9-TS-359 | Integration | Sorting floats with NaN and infinities, and `Float32Array` rounding (`tests/typed.rs`). |
| M9-TS-360 | Integration | Literals in decimal, hex, binary, octal and with separators, 30 digits and more equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-361 | Integration | Arithmetic: `+ - * / % **` with truncating division, negative operands and large powers equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-362 | Integration | Bitwise `& | ^ ~ << >>` over positive, negative and huge operands (all pairs) equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-363 | Integration | Comparison with bigints and numbers (`< <= > >= == != === !==`, NaN, infinities, fractions, 2^64) equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-364 | Integration | Conversions: `BigInt(number | string | boolean | bigint)`, `Number(big)`, `toString(radix)`, `String`, template, `typeof` equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-365 | Integration | Truthiness of `0n` equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-366 | Integration | `BigInt.asIntN` / `asUintN` at several widths equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-367 | Integration | `++`, `--`, `*=`, `for` and `while` loops, factorial of 30, Fibonacci of 150, arrays of bigints equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-368 | Integration | `RangeError` / `SyntaxError` texts: non-integer, bad string, division by zero, negative exponent, radix, too big, negative bits equal bun's (`platypus_ts_tests/tests/bigint.rs`, `bench/bigint.ts`). |
| M9-TS-369 | Unit | Mixing a bigint with a number in arithmetic, unary `+`, and `>>>` are compile errors; comparing with a number is allowed (`web_ui_ts/src/lib.rs`). |
| M9-TS-370 | Integration | `a || b` and `a && b` on numbers give the operand, not a boolean equal bun's (`platypus_ts_tests/tests/logic.rs`, `bench/logic.ts`). |
| M9-TS-371 | Integration | The same on strings equal bun's (`platypus_ts_tests/tests/logic.rs`, `bench/logic.ts`). |
| M9-TS-372 | Integration | The same with a nullable left side (`x || 5`) and with objects equal bun's (`platypus_ts_tests/tests/logic.rs`, `bench/logic.ts`). |
| M9-TS-373 | Integration | Chains (`a || b || c`, `a && b && c`, mixed) equal bun's (`platypus_ts_tests/tests/logic.rs`, `bench/logic.ts`). |
| M9-TS-374 | Integration | In conditions (`if`, `while`, `?:`, `!`) they stay tests, including `obj && obj.v > 3` and `!(n || false)` equal bun's (`platypus_ts_tests/tests/logic.rs`, `bench/logic.ts`). |
| M9-TS-375 | Integration | Defaults (`name || "anonymous"`, an empty string is falsy; a nullable string tests for empty) equal bun's (`platypus_ts_tests/tests/logic.rs`, `bench/logic.ts`). |
| M9-TS-376 | Integration | `for...of` over classes with `[Symbol.iterator]()`: a separate iterator class, an iterator that returns itself, string values, nested loops equal bun's (`platypus_ts_tests/tests/iterators.rs`, `bench/iterators.ts`). |
| M9-TS-377 | Integration | `break` and `continue`, nested iterables equal bun's (`platypus_ts_tests/tests/iterators.rs`, `bench/iterators.ts`). |
| M9-TS-378 | Integration | Spread `[...iterable]` and `Array.from(iterable)` equal bun's (`platypus_ts_tests/tests/iterators.rs`, `bench/iterators.ts`). |
| M9-TS-379 | Integration | Calling `obj[Symbol.iterator]()` and `next()` by hand equal bun's (`platypus_ts_tests/tests/iterators.rs`, `bench/iterators.ts`). |
| M9-TS-380 | Integration | An exhausted iterator that returns itself yields nothing the second time equal bun's (`platypus_ts_tests/tests/iterators.rs`, `bench/iterators.ts`). |
| M9-TS-381 | Unit | A coroutine yields, is resumed with a value, keeps its shadow-stack frames alive while suspended through collections, stays done, and can be finished early under stress GC (`web_ui_rt/src/coro.rs`). |
| M9-TS-382 | Integration | `function*` with `for`, `next()` results, `done`, exhaustion equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-383 | Integration | An infinite generator taken with `break` equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-384 | Integration | A generator of strings, spread and `Array.from` equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-385 | Integration | A generator of objects equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-386 | Integration | `yield*` of a generator, an array and a counter, in order equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-387 | Integration | A `*[Symbol.iterator]()` method (an in-order tree walk with recursive `yield*`) and a `*method()` using `this` equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-388 | Integration | Two generators advanced alternately equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-389 | Integration | `return()` finishes a generator early equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-390 | Integration | `try` / `finally` around a `yield`, a throw inside a generator reaching the caller, and a generator that has thrown stays finished equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-391 | Integration | `next(value)` sending values in (`Generator<number, void, number | undefined>`) equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-392 | Integration | 300 short generators and 20 kept suspended under collection equal bun's (`platypus_ts_tests/tests/generators.rs`, `bench/generators.ts`). |
| M9-TS-393 | Unit | A generator without a written return type, and `yield*` used as a value, are compile errors with a reason (`web_ui_ts/src/lib.rs`). |
| M9-TS-394 | Integration | `Symbol("x")` values compare by identity (`===`, `!==`) equal bun's (`platypus_ts_tests/tests/symbols.rs`, `bench/symbols.ts`). |
| M9-TS-395 | Integration | `symbol.description` and `toString()` equal bun's (`platypus_ts_tests/tests/symbols.rs`). |
| M9-TS-396 | Integration | `Symbol.for` returns one symbol per key, `Symbol.keyFor` finds registered ones (`platypus_ts_tests/tests/symbols.rs`). |
| M9-TS-397 | Integration | `typeof symbol` is `"symbol"` (`platypus_ts_tests/tests/symbols.rs`). |
| M9-TS-398 | Integration | The `symbol` type in annotations and arrays equals bun's (`platypus_ts_tests/tests/symbols.rs`). |
| M9-TS-399 | Integration | `generator.throw()` caught inside the generator equals bun's (`platypus_ts_tests/tests/generators2.rs`, `bench/generators2.ts`). |
| M9-TS-400 | Integration | `throw()` escaping the generator finishes it, with `finally` run (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-401 | Integration | `throw()` before the first `next()` throws and finishes (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-402 | Integration | `return(v)` runs `finally` blocks and reports `v` (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-403 | Integration | `return(v)` before the first `next()` (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-404 | Integration | A `catch` inside a generator does not swallow `return()` (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-405 | Integration | `return()` while a `finally` yields, then `next()` finishing with the value (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-406 | Integration | `return value` in a generator (`Generator<number, number>`) is the final `value` (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-407 | Integration | An early `return` inside a loop (`platypus_ts_tests/tests/generators2.rs`). |
| M9-TS-408 | Integration | An async function returns a value and `await` waits for it equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-409 | Integration | `await` of a plain value takes one tick equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-410 | Integration | The order of async functions, promise reactions, `queueMicrotask` and a timer equals bun's equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-411 | Integration | An async function that throws rejects, and `try/catch` around `await` catches it equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-412 | Integration | `.catch(handler)` returning a replacement value equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-413 | Integration | `.then` chains that change the value's type (number to string) equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-414 | Integration | `.then` returning a promise flattens it, with bun's tick count equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-415 | Integration | `.finally` runs on both outcomes and passes the result through, with bun's ordering equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-416 | Integration | `Promise.all` of promises of different speeds, in order equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-417 | Integration | `Promise.all` rejects with the first rejection equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-418 | Integration | `Promise.race` settles with the fastest equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-419 | Integration | Timers run by due time and then insertion order (`setTimeout` 0, 5, 5, 10) equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-420 | Integration | `setInterval` repeats until `clearInterval` equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-421 | Integration | `clearTimeout` stops a timer equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-422 | Integration | Async methods, async arrows with a block and with an expression body equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-423 | Integration | The executor of `new Promise` settles once; a throwing executor rejects equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-424 | Integration | `return promise` in an async function takes more ticks than `return await promise`, as in bun equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-425 | Integration | 200 async calls under collection (coroutines kept suspended while the collector runs) equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-426 | Integration | `await` in a loop runs the steps in sequence equal bun's (`platypus_ts_tests/tests/promises.rs`, `bench/promises_src.ts`). |
| M9-TS-427 | Integration | `then(f, g)` with both callbacks, fulfilled and rejected, equal bun's (`platypus_ts_tests/tests/promises.rs`). |
| M9-TS-428 | Integration | `Promise.any` resolves with the first fulfilment and rejects with an `AggregateError` holding every reason (`platypus_ts_tests/tests/promises.rs`). |
| M9-TS-429 | Integration | `Promise.allSettled` results (`status`, `value`, `reason`) equal bun's (`platypus_ts_tests/tests/promises.rs`). |
| M9-TS-430 | Unit | Async limits (async generators, `await` outside async, `new Promise` without a type, untyped async return, `then(f, g)`) are compile errors with a reason (`web_ui_ts/src/lib.rs`). |
| M9-TS-431 | Integration | Typed arrays over one `ArrayBuffer` (`Uint8Array`, `Uint32Array`, `Float32Array` with an offset) share memory equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-432 | Integration | Views with offsets and lengths report `length`, `byteOffset` and `byteLength` equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-433 | Integration | Bad view offsets and lengths throw `RangeError` equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-434 | Integration | `subarray` shares memory with its source, including a subarray of a subarray and negative indexes equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-435 | Integration | `array.buffer` of an owning typed array shares its memory equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-436 | Integration | `subarray(..).buffer` is the whole buffer and `byteOffset` is the window's start equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-437 | Integration | `ArrayBuffer.slice` copies (positive and negative indexes) equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-438 | Integration | `DataView` integer getters and setters, both byte orders equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-439 | Integration | `DataView` float getters and setters, both byte orders equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-440 | Integration | `DataView` over a window, its `buffer` and its bounds errors equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-441 | Integration | Views stay alive while their buffer is only reachable through them, under collection equal bun's (`platypus_ts_tests/tests/buffers.rs`, `bench/buffers.ts`). |
| M9-TS-442 | Unit | The host copies bytes into script as a typed array and reads them back; a trailing partial element is dropped (`web_ui_rt/src/typed.rs`). |
| M9-TS-443 | Integration | `structuredClone` of nested objects and arrays equals bun's (`platypus_ts_tests/tests/clone.rs`, `bench/clone.ts`). |
| M9-TS-444 | Integration | The clone is independent of the original (objects, arrays, nested fields) (`platypus_ts_tests/tests/clone.rs`). |
| M9-TS-445 | Integration | `structuredClone` keeps null fields null (`platypus_ts_tests/tests/clone.rs`). |
| M9-TS-446 | Integration | `structuredClone` of a recursive tree type (`platypus_ts_tests/tests/clone.rs`). |
| M9-TS-447 | Integration | `structuredClone` of arrays of arrays and of strings (`platypus_ts_tests/tests/clone.rs`). |
| M9-TS-448 | Integration | `structuredClone` of a typed array copies its elements (`platypus_ts_tests/tests/clone.rs`). |
| M9-TS-449 | Integration | `structuredClone` of numbers, strings, booleans and bigints (`platypus_ts_tests/tests/clone.rs`). |
| M9-TS-450 | Integration | 300 clones under collection (`platypus_ts_tests/tests/clone.rs`). |
| M9-TS-451 | Integration | `WeakRef.deref()` finds its target (`platypus_ts_tests/tests/weak.rs`, `bench/weak.ts`). |
| M9-TS-452 | Integration | `WeakRef<Derived>` typed and used (`platypus_ts_tests/tests/weak.rs`). |
| M9-TS-453 | Integration | An array of `WeakRef`s (`platypus_ts_tests/tests/weak.rs`). |
| M9-TS-454 | Integration | `WeakMap` get/set/has/delete by object identity (`platypus_ts_tests/tests/weak.rs`). |
| M9-TS-455 | Integration | `WeakSet` add/has/delete by object identity (`platypus_ts_tests/tests/weak.rs`). |
| M9-TS-456 | Integration | Graphemes of ASCII text equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-457 | Integration | Graphemes with combining marks equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-458 | Integration | Graphemes of emoji sequences, flags and skin tones equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-459 | Integration | Words of English text with punctuation, numbers and apostrophes equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-460 | Integration | `isWordLike` of word segments equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-461 | Integration | Sentences, including an abbreviation equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-462 | Integration | `segments.containing(index)` equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-463 | Integration | The default granularity is grapheme equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-464 | Integration | A bad granularity is a `RangeError` equal bun's (`platypus_ts_tests/tests/segmenter.rs`, `bench/segmenter.ts`). |
| M9-TS-465 | Integration | `Intl.Locale` language, script, region, base name equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-466 | Integration | Canonical form of mixed-case tags equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-467 | Integration | Unicode extension keywords (calendar, hour cycle, numbering system, collation, case first, numeric) equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-468 | Integration | Options (region, calendar, hour cycle) applied to a tag equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-469 | Integration | `maximize()` equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-470 | Integration | `minimize()` equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-471 | Integration | `maximize`/`minimize` keep extensions equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-472 | Integration | Invalid tags are `RangeError`s equal bun's (`platypus_ts_tests/tests/locale.rs`, `bench/locale.ts`). |
| M9-TS-473 | Integration | `Intl.DisplayNames` of regions equal bun's (`platypus_ts_tests/tests/dispnames.rs`, `bench/dispnames.ts`). |
| M9-TS-474 | Integration | Regions in French, German and Japanese equal bun's (`platypus_ts_tests/tests/dispnames.rs`, `bench/dispnames.ts`). |
| M9-TS-475 | Integration | Scripts equal bun's (`platypus_ts_tests/tests/dispnames.rs`, `bench/dispnames.ts`). |
| M9-TS-476 | Integration | Languages with dialects (`en-US` is American English) equal bun's (`platypus_ts_tests/tests/dispnames.rs`, `bench/dispnames.ts`). |
| M9-TS-477 | Integration | `languageDisplay: "standard"` equal bun's (`platypus_ts_tests/tests/dispnames.rs`, `bench/dispnames.ts`). |
| M9-TS-478 | Integration | Languages in French equal bun's (`platypus_ts_tests/tests/dispnames.rs`, `bench/dispnames.ts`). |
| M9-TS-479 | Integration | A missing `type` is a `TypeError` equal bun's (`platypus_ts_tests/tests/dispnames.rs`, `bench/dispnames.ts`). |
| M9-TS-480 | Integration | Temporal: date fields equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-481 | Integration | Temporal: date week years equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-482 | Integration | Temporal: date constrain equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-483 | Integration | Temporal: date add equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-484 | Integration | Temporal: date with equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-485 | Integration | Temporal: date until equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-486 | Integration | Temporal: date compare equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-487 | Integration | Temporal: date errors equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-488 | Integration | Temporal: date formats equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-489 | Integration | Temporal: time basics equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-490 | Integration | Temporal: time math equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-491 | Integration | Temporal: time compare equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-492 | Integration | Temporal: time errors equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-493 | Integration | Temporal: date time basics equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-494 | Integration | Temporal: date time math equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-495 | Integration | Temporal: date time diff equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-496 | Integration | Temporal: date to date time equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-497 | Integration | Temporal: duration basics equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-498 | Integration | Temporal: duration strings equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-499 | Integration | Temporal: duration math equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-500 | Integration | Temporal: duration total equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-501 | Integration | Temporal: duration errors equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-502 | Integration | Temporal: instant basics equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-503 | Integration | Temporal: instant offsets equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-504 | Integration | Temporal: instant math equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-505 | Integration | Temporal: instant errors equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-506 | Integration | Temporal: now is sane equal bun's (`platypus_ts_tests/tests/temporal.rs`, `bench/temporal.ts`). |
| M9-TS-507 | Integration | Temporal.ZonedDateTime: parse and print equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-508 | Integration | Temporal.ZonedDateTime: fields equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-509 | Integration | Temporal.ZonedDateTime: spring forward equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-510 | Integration | Temporal.ZonedDateTime: fall back equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-511 | Integration | Temporal.ZonedDateTime: convert equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-512 | Integration | Temporal.ZonedDateTime: arithmetic equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-513 | Integration | Temporal.ZonedDateTime: from fields equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-514 | Integration | Temporal.ZonedDateTime: errors equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-515 | Integration | Temporal.ZonedDateTime: now zoned equal bun's (`platypus_ts_tests/tests/zoned.rs`, `bench/zoned.ts`). |
| M9-TS-516 | Integration | Temporal.PlainYearMonth / PlainMonthDay: year month basics equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-517 | Integration | Temporal.PlainYearMonth / PlainMonthDay: year month math equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-518 | Integration | Temporal.PlainYearMonth / PlainMonthDay: year month diff equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-519 | Integration | Temporal.PlainYearMonth / PlainMonthDay: year month compare equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-520 | Integration | Temporal.PlainYearMonth / PlainMonthDay: year month conversions equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-521 | Integration | Temporal.PlainYearMonth / PlainMonthDay: year month errors equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-522 | Integration | Temporal.PlainYearMonth / PlainMonthDay: month day basics equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-523 | Integration | Temporal.PlainYearMonth / PlainMonthDay: month day math equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-524 | Integration | Temporal.PlainYearMonth / PlainMonthDay: month day errors equal bun's (`platypus_ts_tests/tests/monthday.rs`, `bench/monthday.ts`). |
| M9-TS-525 | Integration | Temporal rounding: time units equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-526 | Integration | Temporal rounding: time modes equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-527 | Integration | Temporal rounding: time increments equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-528 | Integration | Temporal rounding: date time equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-529 | Integration | Temporal rounding: instant equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-530 | Integration | Temporal rounding: zoned equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-531 | Integration | Temporal rounding: duration equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-532 | Integration | Temporal rounding: errors equal bun's (`platypus_ts_tests/tests/rounding.rs`, `bench/rounding.ts`). |
| M9-TS-533 | Integration | Intl.getCanonicalLocales: single equal bun's (`platypus_ts_tests/tests/canon.rs`, `bench/canon.ts`). |
| M9-TS-534 | Integration | Intl.getCanonicalLocales: list equal bun's (`platypus_ts_tests/tests/canon.rs`, `bench/canon.ts`). |
| M9-TS-535 | Integration | Intl.getCanonicalLocales: empty equal bun's (`platypus_ts_tests/tests/canon.rs`, `bench/canon.ts`). |
| M9-TS-536 | Integration | Intl.getCanonicalLocales: invalid equal bun's (`platypus_ts_tests/tests/canon.rs`, `bench/canon.ts`). |
| M9-TS-537 | Integration | formatToParts: decimal equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-538 | Integration | formatToParts: currency equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-539 | Integration | formatToParts: percent equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-540 | Integration | formatToParts: other locales equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-541 | Integration | formatToParts: signs equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-542 | Integration | formatToParts: compact equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-543 | Integration | formatToParts: scientific equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-544 | Integration | formatToParts: special equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-545 | Integration | formatToParts: date english equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-546 | Integration | formatToParts: date long equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-547 | Integration | formatToParts: date fields equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-548 | Integration | formatToParts: date other locales equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-549 | Integration | formatToParts: date hour12 equal bun's (`platypus_ts_tests/tests/fparts.rs`, `bench/fparts.ts`). |
| M9-TS-550 | Integration | resolvedOptions: date time format equal bun's (`platypus_ts_tests/tests/resolved.rs`, `bench/resolved.ts`). |
| M9-TS-551 | Integration | resolvedOptions: date time zones equal bun's (`platypus_ts_tests/tests/resolved.rs`, `bench/resolved.ts`). |
| M9-TS-552 | Integration | resolvedOptions: default locale equal bun's (`platypus_ts_tests/tests/resolved.rs`, `bench/resolved.ts`). |
| M9-TS-553 | Integration | resolvedOptions: number format equal bun's (`platypus_ts_tests/tests/resolved.rs`, `bench/resolved.ts`). |
| M9-TS-554 | Integration | resolvedOptions: number currency equal bun's (`platypus_ts_tests/tests/resolved.rs`, `bench/resolved.ts`). |
| M9-TS-555 | Integration | resolvedOptions: number options equal bun's (`platypus_ts_tests/tests/resolved.rs`, `bench/resolved.ts`). |
| M9-API-01 | Unit | The `#[ts_api]` manifest lists every `pub` function with its script name, Rust name, symbol, docs, parameters and result; private functions are left out (`crates/ts_api/tests/api.rs`). |
| M9-API-02 | Unit | The TypeScript declaration is generated from the manifest: `declare namespace`, parameter and result types, handle types, doc comments as JSDoc (`crates/ts_api/tests/api.rs`). |
| M9-API-03 | Unit | The JSON manifest names each symbol and type (`handle:GameObject`, `f64`) for the compiler (`crates/ts_api/tests/api.rs`). |
| M9-API-04 | Unit | The generated `extern "C"` shims call the functions with the C ABI, including `f32`, `i32`, `bool` and handles as raw ids (`crates/ts_api/tests/api.rs`). |
| ~~M9-API-05~~ | Unit | The generated QuickJS bindings install the namespace as a global with typed arguments and results (`crates/ts_api/tests/api.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-06~~ | Benchmark (ignored) | 1,000,000 typed QuickJS calls against the same through an `__platypus_op`-style queue; prints the time per call (`crates/ts_api/tests/api.rs`). (removed 2026-10-28: QuickJS removed) |
| M9-API-07 | Unit | Shims reach the world the host made current; with none they answer their defaults (`crates/ts_api/tests/context.rs`). |
| M9-API-08 | Unit | A nested call inside `context::with` finds no world instead of a second `&mut` (`crates/ts_api/tests/context.rs`). |
| M9-API-09 | Unit | Context scopes nest and restore the previous world (`crates/ts_api/tests/context.rs`). |
| M9-API-10 | Unit | The manifest, `.d.ts` class and JSON describe a value class (`crates/ts_api/tests/values.rs`). |
| M9-API-11 | Unit | The shims pass a value as scalars and return one through a pointer (`crates/ts_api/tests/values.rs`). |
| M9-API-12 | Unit | An `ObjectId` handle is never 0 (even index 0, generation 0) and converts back exactly (`crates/platypus_scene/tests/api.rs`). |
| M9-API-13 | Unit | The `Scene` shims create, parent, move and destroy objects in the current scene, stale ids miss, and with no scene they answer defaults (`crates/platypus_scene/tests/api.rs`). |
| M9-API-14 | Unit | A rotation is a `Quaternion` value; enabled/active flags and layers work through the shims (`crates/platypus_scene/tests/api.rs`). |
| M9-API-15 | Unit | The `Scene` manifest declares the `GameObject` handle and the `Vector3` and `Quaternion` values, and the generated `.d.ts` has the expected signatures (`crates/platypus_scene/tests/api.rs`). |
| M9-API-16 | Unit | Handle class functions are listed per class with the receiver first (`this`); a `set_x` next to `#[property] x` is the property's setter (`crates/ts_api/tests/classes.rs`). |
| M9-API-17 | Unit | The `.d.ts` has `declare class` with static, method and `get`/`set` members; a getter alone is read-only; a class replaces the plain handle alias (`crates/ts_api/tests/classes.rs`). |
| M9-API-18 | Unit | The class shims take the receiver first and call the methods, properties and statics (`crates/ts_api/tests/classes.rs`). |
| M9-API-19 | Unit | `GameObject` and `Transform` of `platypus_scene` work through their shims, a transform shares its object's handle, and the declarations have accessors (`crates/platypus_scene/tests/api.rs`). |
| M9-API-20 | Unit | Value class methods and getters (`#[method(Vector3)]`, `#[getter(Vector3)]` on free functions whose first parameter is the value) are declared inside the value class, with the receiver as `this` and passed as its fields (`crates/ts_api/tests/values.rs`). |
| M9-API-21 | Unit | Strings cross as script string objects (`&str` parameters, borrowed) and a returned buffer (`String` results); the manifest and `.d.ts` say `string` (`crates/ts_api/tests/strings.rs`). |
| M9-API-22 | Unit | A lone surrogate in a script string becomes one U+FFFD for the engine; a well formed string is borrowed, not copied; null is empty (`crates/ts_api/tests/strings.rs`). |

---

## M7 — Lighting

| ID | Kind | What |
|---|---|---|
| M7-FOG-01 | Golden | Distance fog (`WorldView.fog`): red cubes from 3 m to 60 m in four views, clear air, linear (none before the start, all fog past the end), exponential and exponential squared (clearer nearby than exponential, both thick far away); the background stays clear. |
| M7-FOG-02 | Integration | Orthographic cameras fog by depth along the view (two quads at one depth match wherever they are on screen, a deeper one is foggier), and fog covers quads, filled shapes and strokes. |
| M7-FOG-03 | Unit + JS unit | `render.fog` reaches the views of cameras that show it and `null` clears it; an unknown mode is an error; `Camera.fog` (on by default) opts out. `RenderSettings.fog` / `fogMode` / `fogColor` / `fogDensity` / `fogStartDistance` / `fogEndDistance` send the fog only while it's on; scenes save it and bring it back. |
| M7-FOG-04 | Golden + unit + JS unit | Height fog (`Fog.height`, exact exponential integral): a camera 4 m up over a floor sees pillars hazy at the foot and clear at the top, the floor fading to fog far off, and the background thick with fog just above the horizon but nearly clear 30° up. `render.fog`'s seventh argument and `RenderSettings.heightFog` carry it; scenes save it. |
| M7-FOG-05 | Golden + unit + JS unit | Light shafts (`Fog.volumetric`): a low sun through a slatted roof in exponential fog; without shafts the air in front of the back wall is evenly dim, with them it's brighter and banded by the slats' shadows. `render.fog`'s eighth argument (clamped, with an optional albedo) and `RenderSettings.volumetricFog` (defaults for missing fields) carry it; `Light.volumetricIntensity` (default 1, not below 0) goes out with `render.light`. |
| M7-FOG-06 | Golden + unit + JS unit | Fog volumes (`WorldView.fog_volumes`): a box of mist over a pond hides the lower part of a post behind it, the part above shows, a post beside it is clear, and its top edge is soft. `render.fogVolume` follows its object's position and scale, cameras with `fog` off hide volumes, `render.remove` drops them; the `FogVolume` component sends its size, density, colour, blend distance (not below 0) and shape (box or ellipsoid). |
| M7-FOG-07 | Integration + unit + JS unit | Fog culling (`Fog::cull`, `cull_distance`): a view with linear fog ending at 40 m draws the cubes at 10 and 30 m and the near quad and skips (and counts in `WorldStats::fog_culled`) the cubes at 50 and 200 m and the far quad; exponential squared at 0.02 is opaque at about 117.7 m; with culling off, no fog or no density nothing extra is culled. `FogReach` measures perspective views by distance and orthographic ones by depth. `RenderSettings.fogCulling` rides on `render.fog`; `__platypus_render_stats` fills `RenderStats`. |
| M7-FOG-08 | Golden | Spot and point lights in fog (`local_shafts`, worked out per pixel): in dark fog before a black wall, a spot light's cone is lit inside and dark just outside with a sharp edge right up to its tip, nothing above it; a point light glows all round, falling off from its middle. |
| M7-FOG-09 | Conformance + JS unit | Typed arrays cross the op boundary as number lists, read straight from their bytes (`Float32Array`, `Uint32Array`, views from `subarray`, `Uint8Array`); `Mesh.createFlat` / `setFlat` send flat lists (typed arrays as they are, UVs flipped into a `Float32Array`) and make plain arrays only when the mesh is saved. |
| M7-FOG-10 | Golden + JS unit | God rays (`VolumetricFog.sharp_distance`, `sharp_sun`): under a grate of thin bars, with the sun's shafts worked out per pixel near the camera the air ripples with thin beams the volume alone smooths away (the row's total variation at least 10% more); `volumetricFog.sharpDistance` / `sharpSamples` ride on `render.fog`. |
| M7-FOG-11 | Integration + JS unit | Temporal light volume (`cs_volume_light`, `volume::SIZES`): each cell takes one jittered sample a frame blended with its reprojected history, so under a grate of thin bars a row through the averaged volume ripples less than a single frame's (no stair steps); `volumetricFog.resolution` (low, medium, high, ultra) rides on `render.fog` (index 9), `denoising` (HDRP's mode, index 10: none / reprojection / gaussian / both; each cell's samples shifted by a hash of the cell, 64 a cycle, and the volume read through a four-tap filter, so blinds leave no moire or grain). |
| M7-FOG-12 | Integration | The light volume follows a turning sun (0.25 degrees a frame, a fast day) without trailing its old beams: after 60 frames of turning it differs from the same sun held still by less than half as much as a sun 2.5 degrees (10 frames) back would. |
| M7-FOG-13 | Integration + JS unit | The light volume's noise settings (`VolumetricFog.history_weight`, Unreal's history weight, and `samples` per cell per frame; `volumetricFog.historyWeight` / `samples`, op indices 11 and 12): with a still camera under a grate's beams, frame-to-frame change is nil without denoising (it steps instead), small with the defaults (1 sample, 0.9) and less than a third of that with 4 samples and 0.96. |
| M7-FOG-14 | Integration | A turning camera's beams stay close to a still camera's at the same view: each light-volume cell trusts its history less the further it moved (in cells), so a long history (0.96, 4 samples) smears no more than the default while turning (it smeared 40% more before); the history is read through a five-tap Catmull-Rom filter (sharp, so reprojecting doesn't blur); cells whose view moved take `motionSamples` (2) and smear less than with 1. |
| M7-FOG-15 | Integration | A spot light shining at a solid wall's back puts no haze on its front: the volume is read a slice and a half short of a surface (Unreal's depth bias), since the cells at its depth reach behind it (the shed's scanner showed its round cross-section through the planks). Shadowed spot and point lights shaft through the volume; a moving one's history fades by how far its beam swept. |
| M7-SPOT-01 | Integration | A pyramid spot light (HDRP's Pyramid shape: `outer_degrees` high, `aspect` times as wide in tangent) lights a wide, thin rectangle on a wall, dark above, below and past its sides; turned a quarter about its direction (`right` along y) it lights a tall, thin one. |
| M7-SPOT-02 | Unit | `Light.spotShape` (`cone` / `pyramid`) and `aspectRatio` (kept above 0) go out with the light's op. |
| M7-CLOUD-01 | Integration | A cloud layer (HDRP's) covers the background: looking up at a blue sky through dense distance fog (which the background ignores), an overcast deck shows grey. |
| M7-CLOUD-02 | Unit | `render.clouds` reaches every camera's view (`None` by default, `null` clears it); `advance_clouds` carries it on the wind (speed, direction from +x towards +z). |
| M7-CLOUD-03 | JS unit | `RenderSettings.cloudLayer` sends `render.clouds` with its defaults filled in; `null` clears it. |
| M7-CLOUD-04 | Unit | Native: a compiled game's `RenderSettings.cloudLayer` (`#[ts_api]` record `CloudLayerSettings` in `platypus_render_api`) reaches the views with the defaults for the keys left out and drifts on its wind; `null` clears it (`render_sync.rs`). |
| M7-EXP-01 | Integration + JS unit | Auto exposure (`AutoExposure`, `cs_meter` in bloom.wgsl): a dim view and one twenty times brighter settle to the same grey; switching from dim to bright dazzles on the first frame, then eases off over the next; `RenderSettings.autoExposure` rides on `render.post` (index 3). |
| M7-EXP-02 | Integration | Each camera adapts on its own: on one split screen a dim view and one twenty times brighter both settle to the same grey (state keyed by `WorldView.exposure_key`, each viewport metered and graded with its camera's). |
| M7-EXP-03 | Integration + JS unit | Histogram metering (`AutoExposure.low_percent` / `high_percent`, `metering`): averaging everything, a small blazing patch darkens a dim view; between 10% and 80% it's left out and the view shows as it would alone. |
| M7-EXP-04 | Integration + JS unit | Auto exposure blends with the manual exposure (`Grading.fixed_ev`, `transition`): turned off, it's halfway between adapted and manual half a transition later and manual after it; `fixedExposure` / `exposureTransition` / `freezeExposure()` ride on `render.post`. |
| M7-EXP-05 | Integration + JS unit | Scripts read each camera's exposure back (`WorldRenderer::exposure`, `__platypus_exposure` → `Camera.exposure` / `sceneBrightness`): a flat 0.05 view meters and is shown at EV100 log2(0.4); a reset (`reset_exposure`, `Camera.resetExposure()`) makes a cut to a bright view show settled at once where without it it dazzles. |
| M7-EXP-06 | Integration + JS unit | A soft floor (`dark_adaptation` / `dark_below`) and a compensation curve keep a very dark view darker than full adaptation; `QualitySettings.autoExposure` (the player's switch) turns auto exposure off and on. |
| M7-EXP-07 | Integration | A change of the manual exposure (`Grading.fixed_ev`) eases over `transition` (per camera, smoothstep): two stops darker over a second is partway at half a second and there after the second. |
| M7-RP-01 | Unit + JS unit | One render pipeline, as Unity 7 (URP; HDRP and Built-in go away): the manifest's `platypus.lightUnits` (`physical` or `legacy`, the default) reaches the renderer and scripts (`GraphicsSettings.lightUnits`); the old `platypus.renderPipeline` choice no longer picks anything, it only warns. |
| M7-RP-02 | Integration | A quality level's pipeline asset (`PipelineAsset`, Unity's URP asset per quality level): without light shafts a fogged view draws as if none were asked for, and a cap of 32 additional lights draws the nearest 32 of 40 point lights where the default draws all 40. |
| M7-RP-03 | Integration + JS unit | The asset's other settings: with HDR off a bright view clips at white instead of being tonemapped; without additional light shadows a shadowed spot light gets no shadow map. Each quality level carries them (`QualitySettings.volumetricFog`, `hdr`, `additionalLights`, `additionalLightShadows`; Low, the phones' tier, has no light shafts and 8 additional lights without shadows), sent with `render.quality`; the manifest's default level can go by platform (`platypus.quality.default: { Android: "Low", default: "High" }`). |
| M7-HD-01 | Integration + Unit | Real-world light units (`platypus.lightUnits: "physical"`, `WorldRenderer::physical_units`): directional lights' intensity is read as lux (renderer units lux / pi), spot and point lights' as lumens (/ 4 pi²); everything drawn is pre-exposed by the camera's last exposure and the post pass divides it out, so a view at 200000 nits (past fp16's 65504) settles to the same grey as one at 2 nits (the histogram reaching +32 stops). |
| M7-HD-02 | JS unit | A physical camera (`Camera.aperture`, `shutterSpeed`, `iso`, HDRP's defaults f/16, 1/200 s, ISO 200) gives `physicalExposure` = log2(N²/t) - log2(ISO/100); `Light.illuminanceAt(point, normal)` sums lux from every light (lumens to candela over 4 pi, inverse square, cosine); `Light.measureIlluminance` also counts shadows by physics rays (checked by eye in `examples/light-units`: 8 lux in the hall, 81438 in the sun). |
| M7-FX-01 | Unit | `PostProcess`'s built-in table (`EFFECTS`): the script's `PostEffect` names equal the table's, every effect has an `effect` function, at most eight parameters and valid WGSL names. |
| M7-FX-02 | Unit | Passes come out enabled only, ordered by `order` then creation, with their camera; a parameter change bumps `post_version`. |
| M7-FX-03 | Unit | `PostProcess.createCustom` parameters (`"name"`, `"name:vec3"`, `"name:color"`): bad, repeated and extra ones are left out; values land in their slots; a source using `scene_depth` / `scene_normal` is marked as reading depth. |
| M7-FX-04 | Golden + GPU | Every built-in effect on a scene of receding balls: vignette darkens the corners and not the middle; chromatic aberration leaves the middle and fringes the edges; blur softens; pixelate makes constant blocks; film grain moves pixels; grading with saturation 0 is grey and a warm balance is warmer; outline inks silhouettes; CRT cuts the corners; posterize bands; tilt-shift softens off its band; depth of field softens the near ball and leaves the focused one. Contact sheet golden. |
| M7-FX-05 | Golden + GPU | `scene_depth` (metres along the view, background far) and `scene_normal` (world space, rebuilt from depth, zero on the background) reach a custom shader. |
| M7-FX-06 | GPU | A custom WGSL pass runs (inverted light); a source with no `effect`, a type error or a syntax error is logged and skipped, the picture unchanged and later passes still running. |
| M7-FX-07 | GPU | Passes run in order (pixelate then blur differs from blur then pixelate); with two cameras side by side an effect on the left camera stays in its half and the right half is untouched. |
| M7-FX-09 | Integration | A script's `PostProcess.create` / `createCustom` passes reach each camera's `WorldView.post`: disabled ones left out, ordered by `order`, one aimed at a camera only on that camera's view, parameters in their slots, and the renderer's shader is the same one next frame (its pipeline stays cached). |
| M7-FX-08 | GPU | Depth-reading passes work with 4x MSAA (multisampled depth) and behind exposure / tonemapping (the HDR path). |

---

## Later milestones (outline)

- **Networking:** `@sync` fields replicate; `@rpc.server` runs only on the server; prediction and reconciliation under simulated latency and packet loss.
- **Android / Quest:** app launches, renders, survives pause/resume and rotation.
- **VR:** stereo render at the headset's refresh rate; world panel interaction with controllers.
- **iOS:** QuickJS backend passes the full M1-SCR suite; app passes TestFlight.
- **Packaging:** packed build runs from a clean machine with no dev tools installed.
| M9-TS-556 | Integration | The generated `classes()` table lists the registered classes and only the hooks each has (`platypus_ts_tests/tests/components.rs`, `bench/components.ts`). |
| M9-TS-557 | Integration | A compiled component moves its GameObject every frame through the real scene; fields persist; all GC modes. |
| M9-TS-558 | Integration | Host order: `onStart` once, every `onUpdate` before any `onLateUpdate`. |
| M9-TS-559 | Integration | Subclasses inherit hooks and override one; inactive objects are skipped; `destroy` runs `onDestroy`. |
| M9-TS-560 | Integration | A throwing hook disables its component and reports it; the others run; an unknown class is an error. |
| M9-TS-561 | Integration | `fixed_update` reaches only classes with `onFixedUpdate`. |
| M9-TS-562 | Integration | Generics `identityTypes` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-563 | Integration | Generics `firstOf` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-564 | Integration | Generics `mapping` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-565 | Integration | Generics `pairs` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-566 | Integration | Generics `fills` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-567 | Integration | Generics `reducing` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-568 | Integration | Generics `boxes` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-569 | Integration | Generics `stacks` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-570 | Integration | Generics `lists` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-571 | Integration | Generics `subclass` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-572 | Integration | Generics `aliases` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-573 | Integration | Generics `nested` equals bun (`platypus_ts_tests/tests/generics.rs`, `bench/generics.ts`). |
| M9-TS-574 | Unit | Generic mistakes are errors with a reason: cannot infer, exported generic, conflicting inference, generic static or accessor. |
| M2-NAT-01 | Integration | Native reconciler: a description becomes nodes in a real `UiTree` (`crates/web_ui_react/tests/reconcile.rs`). |
| M2-NAT-02 | Integration | State setter re-renders only its component, text updated in place; same value renders nothing. |
| M2-NAT-03 | Integration | Keyed children keep their nodes when reordered, inserted and removed. |
| M2-NAT-04 | Integration | Style diff sends what changed; a removed property resets. |
| M2-NAT-05 | Integration | Components and fragments place their nodes in the container; a component switching output replaces in place. |
| M2-NAT-06 | Integration | Effects and cleanups run in real React's order (log from `js/react/test/native_oracle.test.tsx`). |
| M2-NAT-07 | Integration | `useRef`/`useMemo`/effect without deps keep values and run as React does. |
| M2-NAT-08 | Integration | Portals mount under another node; events bubble through the component tree. |
| M2-NAT-09 | Integration | Capture then bubble, `stopPropagation`, `preventDefault`, state set in a handler is committed before dispatch returns. |
| M2-NAT-10 | Integration | Refs set and cleared, context follows the provider, unmount cleans up and frees. |
| M2-NAT-11 | Integration | An effect that sets state every render is reported after 100 chained updates. |
| M2-NAT-12 | JS unit | Real React's effect/cleanup order for mount, update, removal, replacement and unmount (`js/react/test/native_oracle.test.tsx`). |
| M9-TS-575 | Integration | A TSX counter (useState, style, onClick, text and number children) renders into a real UiTree and handles clicks (`platypus_ts_tests/tests/ui.rs`, `bench/ui.ts`). |
| M9-TS-576 | Integration | A keyed list from `items.map(..)` keeps its nodes when reversed. |
| M9-TS-577 | Integration | `useEffect` with dependencies and cleanup: +1, no rerun, -1 +2, cleanup on unmount. |
| M9-TS-578 | Integration | `useMemo` recomputes only when its dependencies change. |
| M9-TS-579 | Integration | Boolean and string state and `useRef` persist across renders; all GC modes. |
| M9-TS-580 | Integration | Context: a consumer reads the nearest provider, the default without one, and follows the provider (`platypus_ts_tests/tests/ui.rs`). |
| M9-TS-581 | Integration | `ref={r}` writes the node into the ref on attach (an effect sees it). |
| M9-TS-582 | Integration | `useImperativeHandle` fills the parent's ref before the parent's effect runs. |
| M9-TS-583 | Integration | `useSyncExternalStore` follows a store, subscribes once, unsubscribes on unmount. |
| M9-TS-584 | Integration | `memo` skips a child with equal props and renders it when a prop changes. |
| M9-TS-585 | Integration | `forwardRef` passes the ref as the second parameter. |
| M9-TS-586 | Integration | `useReducer` applies actions to the latest state (two dispatches in one handler both count). |
| M2-NAT-13 | Integration | A controlled text field: an accepted (even transformed) edit shows the new value prop, a rejected one sends the old value back (`crates/web_ui_react/tests/reconcile.rs`). |
| M9-TS-587 | Integration | The compiler exports each component's stable id and ordered hook list (`__uiSignatures`). |
| M9-TS-588 | Integration | Hot reload with `Runtime::refresh`: state is kept, except for components in the remount list. |
| M9-TS-589 | Integration | The updater form `setN(n => n + 1)`: two updaters in one handler apply to the latest state (`platypus_ts_tests/tests/ui.rs`). |
| M9-TS-590 | Integration | `style={obj}` with a typed object sets its fields; an optional field left out is not set. |
| M9-TS-591 | Integration | `{...obj}` on a host element sets attributes; on a component it spreads into the props. |
| ~~M9-API-23~~ | Integration | QuickJS bindings: a value class is a plain object (arguments read from it, results new objects) (`crates/ts_api/tests/quickjs.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-24~~ | Integration | QuickJS bindings: `&str`/`String` are JS strings (non-BMP and accents). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-25~~ | Integration | A value object missing a field is a catchable JS exception. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-26~~ | Integration | The `Scene` namespace of `platypus_scene` works from QuickJS on the current scene (`crates/platypus_scene/tests/api.rs`). (removed 2026-10-28: QuickJS removed) |
| M9-TS-592 | Unit | A class field's type is inferred from constants, arithmetic, `C.x` of a constant object and object literals; a call is still an error asking for an annotation. |
| M9-API-27 | Integration | Namespace properties: a `#[property]` function without a receiver is a getter, `set_x(v)` its setter; manifest kinds, `.d.ts` (`let` / `const`) and JSON (`crates/ts_api/tests/ns_props.rs`). |
| M9-API-28 | Integration | The shims of namespace properties take no receiver. |
| ~~M9-API-29~~ | Integration | QuickJS gets accessors for namespace properties (`Cfg.level = 9`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-30~~ | Integration | `Color` (`crates/platypus_engine_api/tests/engine.rs`): constants, `hex` (sRGB to linear), `lerp`, `toHex`, `withAlpha`. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-31~~ | Integration | `Time` follows the host's frames and the time scale (a bad scale reads as 1). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-32~~ | Integration | `input` reports this frame's presses and releases; key repeats are not presses. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-33~~ | Integration | `Screen` and `QualitySettings` are read and set. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-34~~ | Integration | `Gizmos` collect lines and present them to a camera; the host takes the frame once. (removed 2026-10-28: QuickJS removed) |
| M9-API-35 | Integration | `Camera` defaults, field of view clamp, orthographic settings, removal with its object. |
| ~~M9-API-36~~ | Integration | Value classes are JS classes in QuickJS (constructor, methods, getters, instances as results) (`crates/platypus_scene/tests/api.rs`). (removed 2026-10-28: QuickJS removed) |
| M9-TS-593 | Integration | `Color` statics, `new Color`, `lerp`/`withAlpha`/`toHex` work in compiled code (`platypus_ts_tests/tests/engine2.rs`, `bench/engine2.ts`). |
| M9-TS-594 | Integration | Namespace properties (`Time.timeScale = ..`, `Time.deltaTime`, `Screen.fullScreen`, `QualitySettings.vSyncCount`) and `input` work in compiled code. |
| M9-TS-595 | Integration | `Camera.attach(go)` with property assignments, and `Gizmos` (static colour, `drawLine`, `present`) work in compiled code. |
| M9-TS-596 | Integration | The whole `SineDemo` component (copied from `9dc2f51`) compiles and wakes up: camera made with `new GameObject(..)` / `addComponent(Camera, {..})`, music loaded with options, the curve drawn as 1,083 gizmo lines (`platypus_ts_tests/tests/sine_demo_full.rs`). |
| M9-TS-597 | Integration | Keys drive the compiled demo: Space plays the music looped and the tweens move the curve, a digit picks a formula, F5 adds the 24-line centre ring. |
| M9-TS-598 | Integration | `boolean \| undefined` fields: `??`, truthiness, assignment (`bench/nullbool.ts`, bun-compared). |
| M9-TS-599 | Integration | Optional boolean parameters and `=== undefined` (bun-compared). |
| M9-TS-600 | Integration | Optional boolean members of a class (bun-compared). |
| M9-TS-601 | Integration | `NativeHost::properties`: each class of the generated table carries its `@property` list (name, type); a class without any has none (`tests/engine/components2.rs`). |
| M9-TS-602 | Integration | `get_property` / `set_property` through the table: numbers, nullable numbers, booleans, strings (collected between write and read); a wrong kind is an error naming the property and changes nothing. |
| M9-TS-603 | Integration | `save_properties` / `load_properties`: values saved from one component load into another, component references travel as ids; bad entries are reported and the rest apply. |
| M9-TS-604 | Integration | `this.getComponent(X)`, `go.addComponent(X, { .. })` between compiled components: the sibling is found, the added component has its options and runs `onAwake`, a missing class is `undefined`, destroying the object destroys it. |
| M9-TS-605..610 | Integration | `Rng` (`new Rng(seed?)`, `nextDouble`, `next`, `float`, `int`, `bool`) and the shared `Random`: mulberry32 sequences equal the original `random.ts` run in bun (`bench/random.ts`, `tests/engine_api/random.rs`). |
| M9-TS-611..614 | Integration | `LayerMask`: built-in and game layer names (renaming, out-of-range and empty names ignored), `getMask`, `contains`, `everything` / `nothing`, compared with `layers.ts` in bun. |
| M9-TS-615..616 | Integration | `PlayerPrefs`: typed reads with and without fallbacks, truncating `setInt`, `hasKey`, `deleteKey`, `deleteAll`, compared with `prefs.ts` in bun. |
| M9-TS-617..620 | Integration | `Assets`: GUID and path lookups (backslashes and `./` cleaned), `guid:` sources, importer JSON, enumeration, compared with `assets.ts` in bun through a prelude that adapts the shape. |
| M9-TS-621..623 | Integration | `Application` and `SystemInfo` read in compiled code against the manifest and machine the host installs, settable `targetFrameRate` / `runInBackground`, compared with `app.ts` in bun. |
| M9-TS-624..626 | Integration | `TimeSince`, `TimeUntil` and `Time` after three engine ticks, compared with `clock.ts` in bun. |
| ~~M9-API-37~~ | Integration | `Random` in QuickJS gives the TypeScript generator numbers for a seed; an omitted `bool` chance defaults to 0.5. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-38~~ | Integration | `LayerMask` in QuickJS: names, masks, `contains`. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-39~~ | Integration | Log lines reach the host sink with their level; `Debug.assert` logs only when false. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-40~~ | Integration | `PlayerPrefs` in QuickJS, and the ordered changes the host writes to the file. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-41~~ | Integration | `Assets` in QuickJS: lookups, `guid:` sources, importer JSON, polled changes. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-42~~ | Integration | `Application` / `SystemInfo` in QuickJS, script writes returned as requests, focus and pause changes. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-43~~ | Integration | `TimeSince` / `TimeUntil` value classes in QuickJS follow the game clock. (removed 2026-10-28: QuickJS removed) |
| M9-TS-627..636 | Integration | `input` after the engine delivered events and ticked: keys held / pressed / released, mouse position, delta and wheel, mouse buttons as keys, `getAxis` (keys, stick, mouse), `getButton` / `getButtonDown`, gamepads by id; a second program checks the frame after (a key released, a pad gone, a blur), compared with `input.ts` in bun (`inputs`, `inputs2`). |
| M9-TS-637..642 | Integration | `TimeSpan`: `new TimeSpan(ms)` rounding, `of`, `fromX`, parts and totals (negative too), arithmetic, comparison, `toString` constant and custom formats, `parse`, compared with `time.ts` in bun. |
| M9-TS-643..650 | Integration | `DateTime` in New York time: fields, epoch and kind, every standard and custom format, month / year / day arithmetic with clamping, daylight-saving gaps and overlaps, field carrying (`new DateTime(2024, 13, 1)`), ISO parsing, statics, compared with `time.ts` in bun. |
| ~~M9-API-44~~ | Integration | `input` in QuickJS follows the tick (`time::advance`): events become this frame, the stick beats the keys when pushed further, pads are read by id, a blur clears held keys. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-45~~ | Integration | `TimeSpan` and `DateTime` as JavaScript classes in QuickJS: `new X(..)` goes through `create`, members and statics work. (removed 2026-10-28: QuickJS removed) |
| M9-TS-651 | Integration | `Task.delay`, `Task.delaySeconds` and `Task.frame` in an async function wait on the runtime timers advanced with engine time (`tests/engine/task.rs`). |
| M9-TS-652..660 | Integration | `Mathf` (constants, interpolation, stepping, angles, comparisons, powers of two, Perlin noise, colour space, `smoothDamp`): every number printed in full equals the original `math.ts` in bun (`bench/mathf.ts`). |
| M9-TS-661..664 | Integration | `Vector2`, `Vector3`, `Vector4` (all members and statics, four values each paired with every other) and `Vector2Int` / `Vector3Int`, bit-for-bit equal to `math.ts` (`bench/vectors.ts`; `Math.hypot` of three or more numbers uses the native algorithm in both, see `docs/platypus-api.md`). |
| M9-TS-665..670 | Integration | `Quaternion` (construction, `euler` both forms, products, `slerp`, `rotateTowards`, `eulerAngles` over a grid, `lookRotation`, `fromToRotation`) and `Matrix4x4` (`trs`, `mul`, `inverse`, `determinant`, projections, point and vector transforms, `fromColumns`), bit-for-bit equal to `math.ts`. |
| M9-TS-671..674 | Integration | `Rect` / `RectInt`, `Ray`, `Plane` (NaN where the original answers null), `Bounds` and `Pose`, bit-for-bit equal to `math.ts`. |
| ~~M9-API-46~~ | Integration | The math types as JavaScript classes in QuickJS: `new X(..)` through `create`, instances from methods, statics and getters (`crates/platypus_math/tests/quickjs.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-47~~ | Integration | Overloads by argument count in QuickJS (`Quaternion.euler` two forms, `lookRotation`, `Matrix4x4.trs`), and the shapes (`Ray`, `Plane`, `Bounds`, `Pose`). (removed 2026-10-28: QuickJS removed) |
| M9-TS-675 | Integration | The vector-valued members of `Rng` and `Random` (`insideUnitCircle`, `onUnitSphere`, `insideUnitSphere`, `rotation`) equal the original in bun, bit for bit. |
| M9-TS-676..683 | Integration | Animation curves, clips and sampling (`Keyframe`, `AnimationCurve`, `AnimationClip.sampleAnimation`): Hermite evaluation over a custom curve and steps, wrap modes before and after, key editing and indexes, clip length / curve replacement / removal / events, sampling a three-level rig (position, scale, quaternion and Euler channels, `GameObject.active`, a missing path), clip wrap modes, JSON round trip; bit-for-bit equal to `animation.ts` run in bun over `scene.ts` (`bench/anim_clips.ts`). |
| M9-TS-684..691 | Integration | The `Animation` component: named states and `play` / `stop` / `isPlaying`, state properties (`time`, `speed`, `weight`, `normalizedTime`), `crossFade` weights over time, wrap modes of a state (once holds the last frame then stops), clip events (loop passes, once), the default clip and `playAutomatically`, animating `Camera` properties (`fieldOfView`, `backgroundColor.r`, `orthographic`) through the property registry, blending two clips with sign-aligned quaternions, objects inactive in the hierarchy; bit-for-bit equal to `animation.ts` in bun (`bench/anim_player.ts`). |
| M9-TS-692..697 | Integration | The `Animator` and its controller made with the chained builder and with the explicit classes (identical output): parameters, states, transitions on conditions and exit time, triggers used up, `Any` transitions, blend trees with time scales, `play` / `crossFade`, default state, offsets, JSON round trip; bit-for-bit equal to `animation.ts` in bun (`bench/anim_animator.ts`). |
| M9-TS-698..702 | Integration | GameObject and Transform members against `scene.ts` in bun (`bench/scene_objects.ts`): hierarchy (children, `findChild`, `root`, `destroyed`, roots, `hideFlags`, `byId`), world position / rotation / scale / Euler angles composed down the parent chain, `forward/right/up`, `translate` / `rotate` / `lookAt`, `transformPoint` and its inverse, `setParent` keeping the world pose; numbers to three decimals (the scene stores floats). |
| M9-TS-703..706 | Integration | Component lookups against `scene.ts` in bun (`bench/comp_query.ts`): `getComponent` finds subclasses, `getComponents`, `getComponentInChildren`, `GameObject.findObjectOfType`, `removeComponent` / `destroy()`, `transform` / `gameObject` on components; three GC modes. |
| M9-TS-707..710 | Integration | Component lifecycle (`bench/comp_life.ts`): `onDestroy` after removal runs when the host settles, add+remove in one hook never wakes, `onApplicationFocus/Pause` flags (inactive skipped), destroyed objects take their components (and children's) with them. |
| M9-TS-711 | Integration | `go.getComponent(Camera)` / `Animation` / `Animator` finds the engine component on that object only (static `findOn`). |
| M9-TS-712..718 | Integration | Scenes for compiled programs (`bench/scenes.ts`, `platypus_scenes`): a scene file loads (objects, transforms, layer, enabled, `Camera`, the program's components with number, `Vector3` and reference properties; unknown kinds warn; components wake at `settle`); save and load round trip; `GameObject.instantiate` with child remapping and `{ position, rotation, parent }`; references outside the copy stay; additive / single loads, unload, `dontDestroyOnLoad`; prefabs; the `examples/scenes` level file. |
| M9-TS-719 | Integration | An engine object (handle) stringifies as `{}`; script fields beside it are kept. |
| M9-TS-720..722 | Integration | Stack values (`web_ui_ts::sroa`): a vector built, combined and read in one function is not allocated; one that is returned or stored stays an object; aliases that change stay one object. |
| M9-TS-723..725 | Integration | Value classes (`Vector3`, `Color`, `Quaternion`, ...) stringify compactly as their numbers (`[1,2,3]`) and parse back from that or from the object form (`{"x":1,..}`, left-out fields 0, alpha 1) (a difference to the TypeScript classes, by decision). |
| M9-TS-726 | Integration | A `Vector2[]` is passed to the engine in place (`AnimationCurve.fromPoints(points, mode?)`; modes linear / step; default linear). |
| M9-API-48 | Unit | `script_f64s` reads a script `number[]` in place; null and empty give an empty slice. |
| M9-TS-727..730 | Integration | Native physics from compiled code (`bench/physics.ts`): a ball falls and rests on a floor; a ray answers at once (distance, point, normal; a miss); an attached body moves its GameObject; gravity, impulse with mass, body kind. |
| M9-TS-1000..1003 | Integration | Contact hooks on compiled components (`bench/contacts.ts`, `tests/engine/contacts.rs`): a collision tells both objects (other object, impact speed); Stay while touching and Exit (no contact points) when it ends, inherited hooks included; sensors call the trigger hooks; hand-made events skip inactive objects, a hook that destroys its component or throws is safe and reported. |
| M9-TS-1004..1005 | Integration | Unity's `Collision` in compiled hooks (`bench/contacts.ts`): the object hit, its `Collider` (`isTrigger`, `gameObject`), `rigidbody` (null for a static floor), `transform`, `relativeVelocity`, contact points at the floor with normals towards the object told, `impulse`, `contacts` and `getContact(i)` agreeing; a trigger hook gets the other `Collider` (`attachedRigidbody`, `bounds`). The same for `Collision2D` (`otherCollider`, `otherRigidbody`, `normalImpulse`, `enabled`) and `Collider2D`. |
| M9-TS-1006 | Integration | The concrete 2D colliders (`BoxCollider2D`, `CircleCollider2D`, ...) name their body `attachedRigidbody`, as the `Collider2D` base and Unity do (it was `attachedRigidbody2d`): a ball's own Rigidbody2D, none for a floor's BoxCollider2D (`bench/contacts.ts`). |
| M9-TS-1010..1013 | Integration | The component / GameObject surface of scene.ts in compiled code (`bench/comp_api.ts`): `children`, `root`, `parent`, null tests of handles; `components`; `GameObject.roots`, `find`, `byId`; `go.scene`. |
| M9-API-200..209 | Unit | Physics components (`crates/platypus_physics_api/src/tests.rs`): Rigidbody + BoxCollider rest on a floor; a kinematic object moved by script carries its body; colliders remade at the object's scale; centers, triggers and `collider_info` for contacts; fixed and rope joints; a Rope hangs; a CharacterController lands and is grounded; 2D bodies keep z and a 2D ray names its object; kinds save/load/copy/destroy; destroyed objects lose their physics. |
| M9-API-210 | Unit | Raycasts (`crates/platypus_physics_api/src/tests.rs`): a layer mask keeps only the colliders on its layers, a hit names its GameObject, a collider the origin starts inside is skipped (Unity's rule), and an infinite or default distance reaches far targets. |
| M9-API-211 | Unit | Tags: objects are "Untagged" until tagged, `find_with_tag` lists the active objects with a tag in scene order (`crates/platypus_scene/tests/api.rs`); `M9-API-212` (`crates/platypus_scenes/src/kinds_tests.rs`): tags save to and load from scene files and survive copies. |
| M9-API-214 | Unit | `Physics.raycastAll` lists every collider on the ray nearest first (layer mask, start-inside rule) and `overlapSphere` lists the colliders a sphere touches, by layer (`crates/platypus_physics_api/src/tests.rs`). |
| M9-API-213 | Unit | Transform hierarchy like Unity (`crates/platypus_scene/tests/api.rs`): `getChild`, `find("a/b")`, `root`, `isChildOf`, sibling order, vectors through a scaled parent, `rotateAround`, `setParent` keeping the world scale, `detachChildren`. |
| M9-TS-707 | Integration | `getComponentsInChildren`, `getComponentInParent` and `getComponentsInParent` against `scene.ts` in bun (`bench/comp_query.ts` `hierarchy`); three GC modes. |
| M9-TS-1100..1105 | Integration | Physics components from compiled code (`bench/physics_comp.ts`): the component world matches the same ops through `platypus_physics::Physics`; options round-trip through `getComponent`; `ForceMode.Impulse`; FixedJoint and Rope; CharacterController; 2D components, `Physics2D.raycast` and gravity. |
| M9-TS-1200..1207 | Integration | Closures given to the engine (`bench/callbacks.ts`): `input.onKeyDown/onKeyUp/onGamepad*` get codes, flags, ids and values and are removed by `input.off(token)`; a listener keeps captured variables; a Rust listener may unsubscribe inside an event; `Assets.onChanged`, `Application.onFocusChanged` (only on a change) and `SceneManager.onSceneLoaded/Unloaded/ActiveSceneChanged` (scene handles, mode text); all in the normal, stress and no-GC modes. |
| M9-API-300..302 | Unit | `Callback<(..)>` parameters: manifest `fn(f64,string):void` and the declaration `(a: number, b: string) => void`; listener tokens unique and ordered; a script callback without a runtime bridge is ignored. |
| M9-TS-1210..1219 | Integration | Native audio from compiled code (`bench/audio_native.ts`): `audio.load/play/createBus/createEmitter/setListener/setMasterVolume`, `Sound.play({..})` options by name, playback changes, `onEnded`, emitters; `AudioSource` (flat and 3D with an emitter that follows the object, one shots, pause/stop, `playClipAtPoint`) and `AudioListener`; destroying an object stops its sources; scene files load and save both components and play on awake. The commands the host runs on the mixer are checked as `audio.*` ops. |
| M9-TS-1220..1227 | Integration | Rendering data API from compiled code (`bench/render_native.ts`, `platypus_render_api`): `Light`, `MeshRenderer` (primitive meshes by name, script `Mesh`, `Material`), `Texture` (file, pixels, render texture) with camera extras, `Sprite` / `SpriteRenderer`, `LODGroup`, `Mirror`, `ReflectionProbe`, `PlaneRenderer`, `WorldPanel`, `LineRenderer2D`; the example `level1.scene.json` loads its Light, MeshRenderer, inline Material and camera settings and saves them back; the `assets` table (shared textures, meshes, render textures, inline sprites) loads once per entry and round-trips. |
| M9-TS-1228..1230 | Integration | `RenderSettings` (ambient light, procedural sky, bloom, tonemapping; unknown names ignored) and `Cursor` / `CursorLockMode` from compiled code; `CameraFollow` and `CameraOrbit` move their objects when the host runs `late_update_camera_follows` / `late_update_camera_orbits`; a scene file applies its `renderSettings` when it becomes active and saves the current ones. |
| M9-TS-1231..1235 | Integration | `ParticleSystem` (ranges, shape, bursts, curves, flipbook; play/stop/emit commands for the host; `report_particles` runs `onStopped` and `stopAction: "destroy"`), `LineRenderer` (a tube through a mesh renderer of its own, rebuilt on change), `Cloth` (swaps the renderer mesh for a simulated copy and back) and `Primitives.create` (collider hook); all three load from scene files and save the same data again. |
| M9-TS-1236..1238 | Integration | `Gizmos` shapes (ray, wire cube / disc / sphere, frustum, `matrix`, `lineCount`) from compiled code; `Screen` (modes, `setResolution` requests for the host, resolutions, `onChange` listeners run when the host updates the size) and `QualitySettings` (levels from the manifest, validation of names and numbers, level switches tell listeners, the choice is saved as `platypus.quality` and comes back). |
| M9-TS-1239 | Integration | `Model.load` / `instantiate` (options `position`, `rotation`, `scale`, `parent`, `colliders`; an object literal with those keys is the options, not a value): the file is read once, copies asked for before the host reports the description get their nodes when it does (renderers per primitive, glTF materials, colliders through a hook); a scene saves a copy as `"model"` without its nodes and builds them again on load. |
| M9-TS-1500..1510 | Integration | JSX and hooks need no manifest from the caller (`tools/web_ui_ts/tests/jsx_builtin.rs`): a component with no manifests or with another one, a hook-only program (single line), fragments, `{cond && <x/>}`, `.map` children, spread props, text children and conditionals, a JSX syntax error reports its line and the TSX parser's message, TypeScript that is not TSX is not blamed on the TSX parse, an explicit `Ui` manifest is still accepted. |
| M9-TS-1511 | Integration | The `Ui` manifest embedded in `web_ui_ts` equals `web_ui_bridge::manifest_json()` (`tools/web_ui_bridge/tests/embedded_manifest.rs`). |
| M9-TS-1512 | Integration | A JSX program with a generic async function compiles: the UI prelude's style properties (an interface of ~260 fields) get no promise class (`../web-ui/crates/web_ui_ts/tests/jsx_builtin.rs`; the compiler's regress test `a_generic_async_function_gives_a_frontend_prelude_s_types_no_promise_class`). |
| ~~M9-API-100~~ | Integration | A handle in QuickJS is an opaque object: the id is in an internal slot, `JSON.stringify` gives `{}`, no own or enumerable properties, `[object Thing]`, `instanceof`, script-added properties are own (`crates/ts_api/tests/handles_quickjs.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-101~~ | Integration | Handle class statics, methods, properties, setters and `new Class(args)` (through `create`) in QuickJS; a getter alone is read only. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-102~~ | Integration | The id 0 is `null` going out and coming in; optional handle parameters default to `null`. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-103~~ | Integration | A handle of the wrong class, a number or a plain object, a detached method and `new` on a class without `create` are `TypeError`s. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-104~~ | Integration | Modules share one class per handle name; a class named like its namespace is the namespace object. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-105~~ | Integration | Methods with more than four parameters, value results, `&[f64]` and `&[V]` parameters from JS arrays (objects, arrays or instances as elements). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-106~~ | Integration | The same calls from compiled shims (raw ids) and QuickJS agree. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-107~~ | Integration | QuickJS value classes: `toJSON` is the compact array, `X.fromJSON` reads the array (exact length) or the object form (left-out fields 0, alpha 1), and functions accept arrays. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-108~~ | Integration | `GameObject`, `Transform` and `Camera` as handle classes over the real scene (`crates/platypus_engine_api/tests/handles_quickjs.rs`); classes with one id are not interchangeable. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-109~~ | Integration | Handles made by a script and read by the shims (and the reverse), and a handle made by the host with `handle_new`. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-110~~ | Integration | `AnimationCurve` factories, `fromPoints` from an array of vectors, methods on the returned handle. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-111~~ | Integration | `SceneManager`, `Scene` and `Prefab` as handle classes (`crates/platypus_scenes/tests/handles_quickjs.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-112~~ | Integration | A namespace and a class with the same name (`Scene`) merge, whichever is registered first. (removed 2026-10-28: QuickJS removed) |
| M9-API-113 | Integration | `QuickJsRuntime::add_native` installs a native API and reinstalls it after `reset()` (`crates/platypus_script/tests/native.rs`). |
| M9-API-120 | Integration | Every function of every manifest (namespaces, class statics, methods, properties, value classes) exists in QuickJS after `platypus_native::register_quickjs` (`crates/platypus_native/tests/surface.rs`). |
| ~~M9-API-121~~ | Integration | Methods of one class with the same script name dispatch by argument count (`this` is passed on); no version for the count is a `TypeError`. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-122~~ | Integration | A JS function passed as a `Callback` is kept (survives scripts ending and a collection), called with the event's arguments, and `off(token)` removes it (`crates/ts_api/tests/callbacks_quickjs.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-123~~ | Integration | Handle and boolean callback arguments reach JS as handle objects / `null` and booleans; a callback with no arguments. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-124~~ | Integration | An exception in a JS callback is recorded (`take_errors`), the other callbacks still run, and a callback may subscribe from inside a call. (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-125~~ | Integration | A callback survives repeated collections while only the engine holds it; a non-function is a `TypeError`. (removed 2026-10-28: QuickJS removed) |
| M9-API-126 | Integration | Physics from QuickJS: a Rigidbody with a BoxCollider falls and rests on a floor at y = 1 (as the compiled test), `ForceMode` / `RigidbodyConstraints`, a wrong handle is a `TypeError` (`crates/platypus_native/tests/physics.rs`). |
| M9-API-127 | Integration | Raycast from QuickJS: distance, point, normal of the hit, a miss and a too-short ray are `null`, `maxDistance` optional. |
| M9-API-128 | Integration | Bodies, colliders and a rope joint made from script; gravity getter/setter; bad arguments are `TypeError`s. |
| M9-API-129 | Integration | `CharacterController` grounded and moving, `Rope` points, as the compiled tests. |
| M9-API-130 | Integration | 2D: `Rigidbody2D` rests on a 2D floor with z kept, `Physics2D.raycast` names the object. |
| M9-API-131 | Integration | `FixedJoint` holds a body, `HingeJoint` properties, `MeshCollider.setMesh` from arrays. |
| M9-API-132 | Integration | Audio from QuickJS: the host receives Load / Bus / Emitter / Play / Set / Stop / Listener commands with the script's values; `onEnded` runs when the host reports (`crates/platypus_native/tests/audio.rs`). |
| M9-API-133 | Integration | `AudioSource` / `AudioListener` components, one-shots and static `playClipAtPoint`. |
| M9-API-134 | Integration | `input.on...` listeners get the events' arguments, tokens and `off` (`crates/platypus_native/tests/services.rs`). |
| M9-API-135 | Integration | `Assets.onChanged`, `Application.onFocusChanged`, `Screen.onChange` callbacks and `Time`. |
| M9-API-136 | Integration | `Rng` handles and `Random` agree with the compiled shims for one seed. |
| M9-API-137 | Integration | Scenes from script: serialize, load additively, instantiate a prefab, `onSceneLoaded` / `onSceneUnloaded` / `onActiveSceneChanged`. |
| M9-API-138 | Integration | `Cursor`, `Screen` and `QualitySettings` property pairs. |
| M9-API-139 | Integration | `Light`, `MeshRenderer`, `Material` (enums, colors, numbers, handles), and the host's view of the data (`crates/platypus_native/tests/render.rs`). |
| M9-API-140 | Integration | `Texture`, `Mesh.create` from arrays, `Sprite`, `SpriteRenderer`. |
| M9-API-141 | Integration | `RenderSettings`, `Primitives`, `LineRenderer.setPositions`, `Cloth`, `ParticleSystem`. |
| M9-API-142 | Integration | `ParticleSystem.onStopped` runs when the host reports the system stopped. |
| M9-API-143 | Integration | `Model.load` / `instantiate` with optional values left out. |
| M9-API-144 | Integration | Every component class with `attach` (and assets with `create()`): each get/set property round-trips its own value (265 properties, `surface.rs`). |
| M9-API-145 | Integration | GC stress: tiny collection threshold, thousands of handle objects and 200 engine-held callbacks stay correct. |
| M9-TS-1600 | Integration | An effect whose cleanup is an arrow around a void call (`return () => clearTimeout(id)`) and a setter inside the timer compile (`tools/web_ui_ts/tests/react_front.rs`; was a Cranelift verifier error). |
| M9-TS-1601 | Integration | Parameter types come from their default values (`phase = 0`, `name = "x"`, `on = false`). |
| M9-TS-1602 | Integration | A program class named like an engine handle (`class Scene`) shadows it (was a panic). |
| M9-TS-1603 | Integration | `Text`, `Span`, `Input`, `TextArea`, `Image` are the intrinsic elements. |
| M9-TS-1604 | Integration | A program component named `Text` keeps its meaning. |
| M9-TS-1605 | Integration | Text, numbers, lists and `cond && <x/>` are children of a user component (`children?: ReactNode`). |
| M9-TS-1606 | Integration | `key={4}` and boolean children. |
| M9-TS-1607 | Integration | `onClick={f}` with a 0-parameter function, `undefined` handlers, an optional `onPress` prop, `<Btn />` for all-optional props. |
| M9-TS-1608 | Integration | `style` values that are `number \| string`, or `undefined` (`cursor: on ? "pointer" : undefined`). |
| M9-TS-1609 | Integration | `useState(() => 5)`, `useState(read)`, `useState<number[]>([])` and setters inside an effect. |
| M9-TS-1610 | Integration | `PlatypusStyle` constants and spreads, `React.ReactNode`, a function returning `PlatypusStyle`. |
| M9-TS-1611 | Integration | Event fields `shiftKey`, `ctrlKey`, `code`, `deltaY`, `scrollTop`, `target.value`. |
| M9-TS-1612 | Integration | `useRef<PlatypusElement>(null)` with `.focus()`, `.blur()`, `.scrollTo(x, y)`. |
| M9-TS-1613 | Integration | `static get twice()` reads like a field. |
| M9-TS-1614 | Integration | A component with `return null` and `return <box/>`. |
| M9-TS-1615 | Integration | `createRoot().render(<App />);` as a top-level statement lowers to `UiRoot.mount(0, el)` in the init function (imports `ts_ui_mount`); top-level expression statements run in source order. |
| M9-TS-1616 | Integration | `[number, number]` and `[number, number][]` are arrays (`react_front.rs`). |
| M9-TS-1617 | Integration | `Record<NumericEnum, V>` with computed enum keys is an array indexed by the enum. |
| M9-TS-1618 | Integration | A `const` arrow that calls itself (`setTimeout(loop, 16)`) and a top-level `let` arrow that is reassigned. |
| M9-TS-1700 | Integration | `RenderSettings.skybox = { .. }` and `.bloom = { .. }` (and `= null`) compile to the per-field setters: off, on with the defaults, then each key (`sunDirection: null` is `skyHasSun = false`); `bench/facade.ts`. |
| M9-TS-1701 | Integration | `new GameObject(name, { parent, position, rotation, scale, layer, active })`: `parent` first (`null` is no parent), `position` / `rotation` / `scale` are local to the parent. |
| M9-TS-1702 | Integration | `Camera` `rect`, `layerCullDistances` (read, element write, assign), `horizontalFieldOfView`, `Camera.main` (a static function with no arguments read as a property), `Screen.windowSize`, `QualitySettings.names`: facade members written in TypeScript (`lower/facade.ts`). |
| M9-TS-1703 | Integration | `new Color(r, g, b)`, `new Material(color, emission, smoothness, unlit)`, `material.withTexture(t)`, `GameObject.createPrimitive(kind, { position, scale, name })`. |
| M9-TS-1704 | Integration | `lod.setLODs([..])`, Cloth `pins` / `sphereColliders` / `pinBox` options, `scene.getRootGameObjects()`. |
| M9-TS-1705 | Integration | The `AnimatorController` builder (`addParameter`, `addState` with a blend-tree object and options, `addTransition` with conditions) over the native controller; `animator.getCurrentAnimatorStateInfo()`. |
| M9-TS-1706 | Integration | `Sprite.create(texture, rect, pivot, ppu)` and `Sprite.grid(texture, columns, rows, pivot?, ppu?)`. |
| M9-TS-1707 | Integration | `addStyleSheet` / `removeStyleSheet` / `loadFont({ family, src, weight })` queue requests for the host (`UiResources`); `input.gamepads()` and `input.on("gamepadconnected" / "gamepaddisconnected", fn)` return an unsubscribe function. |
| M9-TS-1708 | Integration | ParticleSystem options (`[min, max]` ranges, `bursts`, `shape`, `colorOverLifetime`, `sizeOverLifetime`), `points` / `positions` lists (`setPoints` / `setPositions` as setters), `sprite: null`. |
| M9-TS-2000 | Integration | `AnimationCurve.fromPoints([[t, v], ..])` pairs (facade) next to the native `Vector2[]` form. |
| M9-TS-2001 | Integration | `QualitySettings.onLevelChanged` (and the other subscribe calls) return an unsubscribe function; a `Record<FullScreenMode, string>` is indexed by `Screen.supportedFullScreenModes`. |
| M9-TS-2002 | Integration | A callback that returns nothing on one path and a function on another (an effect with an early `return;`) is nullable. |
| M9-TS-2003 | Integration | Array literals of mixed element types are tuples (objects with fields `0`, `1`, ..): `as const` rows, destructuring in `for-of`, `t[1]`. |
| M9-TS-2004 | Integration | Closure parameters with defaults and no annotation (`scale = 0.75`) may be left out. |
| M9-TS-2005 | Integration | `void expr` evaluates and yields nothing. |
| M9-TS-2006 | Integration | A `Record<union, V>` is indexed by a `string` from the engine. |
| M9-TS-2007 | Integration | `{ x, y }[]` goes where `Vector2[]` is expected (setter, `cond ? list : []`). |
| M9-TS-2008 | Integration | `for (const t of [a, b])` over unrelated types runs the body per element. |
| M9-TS-2009 | Integration | A component class no `register(..)` names is in the class table with `registered == false` (so `addComponent(Class)` works); the registered ones start as before. |
| M9-TS-2010 | Integration | `const set = <K extends keyof T>(key: K, value: T[K]) => ..` is written once per literal key it is called with. |
| M9-TS-2011 | Integration | `cond ? "50%" : 4` as a style value with no type around it. |
| M9-API-500 | Unit | `UiResources` requests come out in order with stylesheet ids; the queue is emptied by `take_requests`. |
| M9-TS-1800 | Unit | A relative import pulls the file in before the importer; `export` is dropped from non-entry files. |
| M9-TS-1801 | Unit | `@platypus/*` and `react` imports are erased; an aliased name is renamed to the real one. |
| M9-TS-1802 | Unit | Colliding top-level names are renamed (`name_2`) in the dependency, references included. |
| M9-TS-1803 | Unit | Imports through re-exports (`export { x as y } from`, `export *`) and aliases reach the declaration. |
| M9-TS-1804 | Unit | A renamed shorthand property keeps its key (`{ count: n_2 }`). |
| M9-TS-1805 | Unit | `import "./x.css"` is listed, not read; a missing module or export is an error naming it. |
| M9-TS-1806 | Unit | `export default <expression>` gets a generated name that importers use. |
| M9-TS-1810 | Unit | Manifests become `declare module "@platypus/engine"` declarations (classes, value classes, statics, properties, namespaces, callbacks) and the ambient text is appended. |
| M9-TS-1830 | Unit | `.meta` files are made for new assets, kept (GUID unchanged) for old ones, not for `package.json`. |
| M9-TS-1831 | Unit | A moved asset keeps its GUID; a gone one is an orphan, deleted with `--prune`. |
| M9-TS-1840 | Unit | CSS bundling: `@import` joined, small `url()` inlined as `data:`, large copied with a hash, missing ones warned. |
| M9-TS-1850 | Unit | `tsconfig.json` comments and trailing commas are stripped. |
| M9-TS-1851 | Unit | Game config from `package.json` `platypus` and `tsconfig.json`. |
| M9-TS-1852 | Integration | A build writes `game.pbundle`, `game.css`, the named assets and `.meta`; a compile error fails the build. |
| M9-TS-1860 | Unit | `build/.platypus-reload` holds `{seq, ok}` or `{seq, ok:false, error}`. |
| M9-TS-1861 | Unit | The watch fingerprint changes with sources, not with `build/`. |
| M9-TS-2300 | Unit | `types/platypus.d.ts` is deterministic; it declares the engine and UI names (classes, namespaces, hooks, components, types) as globals, and `@platypus/engine`, `@platypus/react`, `react` as re-export modules; nothing is `export`ed outside them. |
| M9-TS-2301 | Unit | Calls have an options-object form (`audio.load(path, { stream })`), creatable classes have constructors and `Class.create({..})`. |
| M9-TS-2302 | Integration | A program with no imports at all compiles (names are globals). |
| M9-TS-2303 | Integration | The old `import { .. } from "@platypus/engine"` forms still compile (the imports are erased). |
| M9-TS-2304 | Unit | The generated `build/.tsc/tsconfig.json` extends the game's, keeps its `include`, adds `platypus.d.ts`, forces module detection and `jsx: preserve`. |
| M9-TS-2305 | Integration | With `tsc`: a program with no imports type-checks, a wrong call (`new Vector3(1, 2)`) fails with TS2554, the old import forms (engine, `react`, `@platypus/react`, JSX) type-check. Skipped with a message when `tsc` is not found. |
| M9-TS-2306 | Integration | The generated declarations alone have no `tsc` errors with `skipLibCheck` off. Skipped without `tsc`. |
| M9-TS-2307 | Integration | All the examples type-check against the generated declarations (`tsc` ok, no `node_modules` in the games). Skipped without `tsc`. |
| M9-TS-2308 | Unit | No example imports `@platypus/engine`, `@platypus/react` or `react`. |
| M9-TS-2310 | Unit | Options-object overloads: leading required parameters stay positional, a required parameter after an optional one becomes optional, `function in(..)` is left out, creatable handle classes get constructors and `create(options)`, component handles get `transform` and `getComponent`. |
| M9-TS-2311 | Unit | A compiler built-in (`tools/web_ui_ts/src/builtins.rs`) replaces the native member of the same name in the generated class (a static of a namespace is a `function`), its constructors replace the generated ones, and its top-level names and the `<Value>Like` types they name are exported by `@platypus/engine` (`types_dts.rs`). |
| M9-TS-2312 | Unit | A program with no library imports bundles the same way (`library_imports` empty). |
| M9-TS-1900 | Integration | The object writer's output (size and hash of three programs) is unchanged by the generic code generation. |
| M9-TS-1901 | Integration | A program compiled in process (`jit::compile_and_load`) runs: exported functions called through their addresses. |
| M9-TS-1902 | Integration | JIT code uses the runtime (strings, arrays, `Math`) through the generated `ts_rt_*` symbol table. |
| M9-TS-1903 | Integration | An engine function the host does not provide is an error naming its symbol, before any code runs. |
| M9-TS-1904 | Integration | A JIT-compiled component program: the class table is read at run time and `NativeHost` drives it over the real scene. |
| M9-API-600 | Integration | Reading the manifests registers the shim addresses: every manifest function symbol resolves with no hand-kept list. |
| M9-API-601 | Unit | The runtime's generated symbol table lists its `extern "C"` exports. |
| M9-API-610 | Unit | A native bundle is JSON with a format number and a source; other formats and missing sources are errors. |
| M9-API-611 | Integration | A compiled component gets a GameObject and `onUpdate` every frame (`platypus_app::native`). |
| M9-API-612 | Integration | Timers of a compiled game run from the frame's clock. |
| M9-API-613 | Integration | A mounted root is drawn into the screen's `UiTree` and a click reaches its handler. |
| M9-API-614 | Unit | A game that does not compile is an error naming the compile step, not a panic. |
| M9-API-615 | Integration | A hot reload of a compiled game keeps the objects, the `@property` fields of components and the UI's hook state, with the new code running. |
| M9-API-616 | Integration | A reload that does not compile keeps the old game running. |
| M9-API-617 | Unit | The `build/.platypus-reload` note of a failed build gives its error. |
| M9-API-800 | Integration | Keys sent as `__platypus_input` arguments reach `input` state and the `onKeyDown` closures of a compiled game. |
| M9-API-801 | Integration | `preventDefault()` in a compiled handler is the answer the interaction layer gets (`Native::ui_event`). |
| M9-API-802 | Integration | `Native::fixed_tick` steps the physics world and the compiled Rigidbody's object falls in the scene. |
| M9-API-803 | Integration | Audio commands of a compiled game come out of `take_commands`, and `Native::audio_ended` runs its `onEnded` closures. |
| M9-API-804 | Integration | `Screen.onChange`, `QualitySettings.onLevelChanged` and `Application.onFocusChanged` closures of a compiled game run from the host calls; a `spawn: false` class gets no starting object. |
| M9-API-805 | Unit | `{ spawn: false }` is read from the `register(..)` calls of the source. |
| M9-API-806 | Integration | `loadSceneAsync` of a compiled game reads the file from the game folder and `onSceneLoaded` runs; `Assets.onChanged` closures run on the host's changes. |
| M9-API-807 | Manual | `platypus-build dev` writes `build/.platypus-reload`; a screenshot run with `PLATYPUS_RELOAD_AT_FRAME` after a source edit and rebuild reloads the native game and draws the new code (checked with a boxes copy: colour change shows after the reload). |
| M9-API-808 | Integration | Only `register()`ed classes get a starting object (`NativeClass.registered`), `addComponent` works for the others, and `e.target.type` is the element kind of the event's target. |
| M9-API-620 | Integration | A compiled game's camera, light and cube reach the renderer's views through `render_sync` (no GPU). |
| M9-API-700 | Integration | `render_sync` turns planes, `RenderSettings` (skybox, bloom, tonemapping) and quality into the renderer's views, and a second sync leaves them as they were (no GPU). |
| M9-API-1000 | Unit | A payload written after a host reads back entry by entry (deflate for compressible data, stored for tiny) with the right start offset (`platypus_core/src/payload.rs`). |
| M9-API-1001 | Unit | A file or buffer without the `IRONPAYL` trailer has no payload (`Ok(None)`), also an empty one. |
| M9-API-1002 | Unit | Payload paths with `..`, absolute, drive, backslash, empty or `.` parts are refused on write, and a table with one is refused on read. |
| M9-API-1003 | Unit | Duplicate paths, a damaged entry (CRC) and a trailer of another format version are errors. |
| M9-API-1004 | Unit | `extract` writes every file; the payload id changes with the content and not with a re-read. |
| M9-API-1005 | Unit | A payload followed by padding and an Authenticode certificate table (synthetic PE32+ header) is found before the certificate. |
| M9-API-1010 | Unit | `platypus_app::payload::prepare` of an exe without a payload gives `None` (the plain host starts normally). |
| M9-API-1011 | Unit | The payload is extracted once into a cache folder (marker file, second start reuses it), a new build gets a new folder and the old one is removed, another game's folder stays. |
| M9-API-1200 | Unit | The packaged game's data folder is `--data`, else `$PLATYPUS_DATA`, else `<exe dir>/<dataDir>` (`platypus_app/src/asset_root.rs`); an empty variable is ignored. |
| M9-API-1201 | Unit | A `--data` or `$PLATYPUS_DATA` that names a missing folder is an error naming the flag or variable, not a fallback. |
| M9-API-1202 | Unit | No data folder for a game that needs one is an error naming the folder looked for (`platypus.dataDir`), `--data` and `PLATYPUS_DATA`. |
| M9-API-1203 | Unit | A game with `platypus.dataRequired: false` runs from the extracted folder without a data folder; a payload without the field needs one. |
| M9-API-1204 | Unit | CSS `url()`s rebase onto the code folder (`css_base`); `AssetRoot::resolve` refuses paths outside the root. |
| M9-TS-2400 | Unit | Package metadata defaults: title, exe, company, version, copyright, description, identifier, icon from `package.json`; the folder name when nothing is given (`platypus_build/src/package.rs`). |
| M9-TS-2401 | Unit | `platypus.*` fields override the package.json ones, flags override both; the exe name is made file-name safe and loses `.exe`. |
| M9-TS-2402 | Unit | The payload's `package.json` carries the resolved version, title and icon entry. |
| M9-TS-2410 | Unit | Data collection takes the other `build/` files (CSS references; not the bundle, `game.o`, `*.exe`, dot files, asset copies, the output's own data folder), the named assets with `.meta`, `platypus.include` or the default `assets` folder; an unsafe asset path is an error. |
| M9-TS-2411 | Unit | `1.2.3`, `2.0.0-beta.1+x`, `1.2.3.4`, `junk` become four-part Windows versions. |
| M9-TS-2412 | Integration | `package` with a stand-in host writes one file whose payload holds the bundle, assets, rewritten package.json and icon, whose PE resources carry the version and a four-size icon, and on which `--sign-cmd` ran; packaging a packaged file replaces its payload. |
| M9-TS-2420 | Unit | A PNG becomes an `.ico` with 16, 24, 32, 48, 64, 128 and 256 px images that decodes (ts-native's `ts_build/src/icon.rs`, re-exported by `web_ui_build` and `platypus_build`). |
| M9-TS-2421 | Unit | A non-square image is centred on a square; an `.ico` passes through unchanged; garbage is an error. |
| M9-TS-2430 | Unit | Version info (ProductName, CompanyName, FileDescription, LegalCopyright, FileVersion, ProductVersion, OriginalFilename, 1.2.3.0 numbers) and the four icon sizes written into a PE file read back, and a payload appended after the edit is found (Windows; `platypus_build/src/pe.rs`). |
| M9-TS-2440 | Manual | `cargo test -p platypus_build -- --ignored standalone` (needs a built `platypus_app`, GPU): packages `examples/hello`, deletes the game folder and runs the exe from another folder with `--screenshot out.png --frames 5`. Checked by eye for hello (a log-only game, background colour) and boxes (the stripes image from `assets/` shows). |
| M9-TS-2550 | Unit | Globs (`platypus_core::glob`): `*` stays inside one path part, `**` crosses parts, `?`, case-sensitive; a plain path in `include` means the folder below it. |
| M9-TS-2551 | Unit | Dynamic path inference (`web_ui_ts::assetpaths`): templates and `+` chains become globs, one `*` per hole (nested holes too); prefix-less paths, paths without a file name, URLs and text with spaces are refused; whole literals and lines are reported. |
| M9-TS-2552 | Unit | `include` / `exclude` selection (`platypus_build::include`) and `collect_files`: globs work, a pattern's matches are copied under a narrowed `include`, `exclude` removes files, an unmatched `include` is a warning not a silent drop. |
| M9-TS-2553 | Manual | `platypus-build package examples/emoji --host target/debug/platypus-app.exe --out <dir>/emoji.exe`, then `emoji.exe --screenshot out.png --frames 150` from that folder with `PLATYPUS_LOG_FILE`: no `not found`, the sounds decode and the SVG emoji are drawn (checked 2026-10-22). |
| M9-TS-2554 | Unit | Pack placement (`platypus_build::packs`): an asset only one scene names goes to that scene's pack, one two scenes name, or the code, a dynamic path or `include` takes goes to `assets.dat`; prefabs are followed; the scene file is the first entry of its own pack; scene slugs stay distinct. |
| M9-TS-2556 | Unit | Two builds of the same files write identical bytes and remove an old pack; two keys that differ only in case are an error. |
| M9-TS-2558 | Unit | A pack written by the build reads back byte-identical through `platypus_pack::Pack` and `Vfs` (GUIDs and importer text from `.meta`, LZ4 for text, mp3 stored, `verify`), and `pack-info` lists it. |
| M9-TS-2559 | Unit | `find_host` picks the most recently built `platypus_app` among the candidates (a stale release build does not beat a fresh debug one); `package` prints which host it used (`platypus_build::package::newest_host`). |
| M9-TS-2557 | Integration | A compiled program calls `Assets.list("assets/sfx/*.wav")` and gets the sorted keys as a `string[]`, with `exists` and `packOf`, in every GC mode (`tools/platypus_ts_tests/tests/engine_api/assets_native.rs`). |
| M9-TS-2560 | Unit | `--codec zstd`: `parse_codec`, a pack written with zstd reads back (whole and across a chunk boundary), `index.json` names the codec, `pack-info` lists `zstd`. |
| M9-TS-2600 | Unit | The payload holds `build/game.pbundle`, `build/game.css`, `package.json`, the icon and the bundle-named assets only while those total at most 256 KiB (exactly at the limit: embedded, one byte over: none); `.meta`, unnamed assets and CSS files are never embedded. |
| M9-TS-2601 | Unit | `platypus.dataRequired` is false for a game without assets and for one whose only assets are embedded essentials (a `.meta` does not count); an unnamed file in `assets/` makes it true. |
| M9-TS-2602 | Unit | `--data-dir` accepts one plain folder name and refuses empty, `.`, `..`, separators, drive letters and dot names. |
| M9-TS-2603 | Integration | `package` copies the assets to `<out dir>/data/` with the same relative paths (a 300 KiB file byte for byte, `.meta`, scenes, CSS files), the exe's table of contents has none of the large or unnamed ones, `--data-dir` renames the folder and tells the exe, `--no-data` writes no folder, a bad name is an error. |
| M9-TS-2610 | Manual | `cargo test -p platypus_build -- --ignored standalone_data` (needs a built `platypus_app`, GPU): `examples/boxes` plus a 300 KiB padding asset packaged, the game folder deleted, run from another folder with `--screenshot` (stripes load from `data/`), then with `data/` deleted: exit code 1 and "data folder was not found". |
| M9-API-1300 | Unit | Every template variable resolves (`username`, `firstName`, `lastName`, `fullName`, `year`, `date`, `name`, `title`, `company`, `version`, `env:`). |
| M9-API-1301 | Unit | `$${` is a literal `${`; a lone `$` stays. |
| M9-API-1302 | Unit | An unknown variable is an error with the file, line and column of the `${..}` and the field name. |
| M9-API-1303 | Unit | `${company}` inside `copyright` (and other fields) resolves through the field; a reference cycle is an error. |
| M9-API-1304 | Unit | `${env:NAME:-fallback}`; an unset `${env:NAME}` is an error. |
| M9-API-1305 | Unit | An unterminated `${`, an empty `${}` and broken JSON (with its line) are errors. |
| M9-API-1306 | Unit | Name splitting: empty, one, two and three words, extra spaces, apostrophes, hyphens, non-Latin names. |
| M9-API-1307 | Unit | An empty full name falls back to the account name; one word gives an empty last name; GECOS parsing. |
| M9-API-1308 | Unit | The identifier is sanitised (spaces, punctuation, leading digit, empty parts). |
| M9-API-1309 | Unit | The platform section overrides for that platform; all platform sections leave the result. |
| M9-API-1310 | Unit | Deprecated fallback: with no `project.json` the `platypus` section and `package.json` fields are used without templates; no files: defaults named after the folder. |
| M9-API-1311 | Unit | `package.json` is not read at all when a `project.json` exists (not its fields, not even a broken file). |
| M9-API-1312 | Unit | Overrides (flags) are literal and other fields see them. |
| M9-API-1313 | Unit | A resolved project round-trips with no templates; unknown keys are kept and expanded once. |
| M9-API-1314 | Unit | Omitted fields take their defaults silently (title/company from the first name, version `0.1.0`, license `private`, exe without apostrophes, copyright, identifier, description); the omitted ones are listed for the package warnings. |
| M9-API-1315 | Unit | A leading `//` comment line is allowed and keeps line numbers. |
| M9-API-1316 | Unit | Civil dates from days; the system date is plausible. |
| M9-API-1317 | Unit | The system user has an account name. |
| M9-API-1318 | Unit | `license` defaults to `private`, is validated case-insensitively against the list, `custom` takes `licenseFile`, the npm mapping. |
| M9-API-1321 | Unit | `name` is the only required field: missing or empty is an error naming `project.json`; a command-line override counts. |
| M9-API-1322 | Unit | An explicitly empty string field stays empty (no default), is listed in `empty_fields` with a warning text, and round-trips through the resolved project. |
| M9-API-1330 | Unit | `renderer` in `project.json`: left out it is `auto` (not written back by `to_json`); `vulkan`, `gles` and `cpu` are kept and round-trip, a known key (not in `extra`); `gles` and `cpu` are UI-only; an unknown value warns naming `renderer` and counts as `auto`. |
| M9-API-1331 | Unit | The old `type` (`app`, `game`) gets the one-line warning (`type` is replaced by `renderer`) and is ignored: not mapped to a renderer, not kept in `extra`, not written back. |
| M9-API-1332 | Unit | `Renderer::first_set` picks the first renderer that is set (command line, then build argument, then project), `auto` when none is; every value parses back from its name. |
| M9-API-1320 | Unit | `platypus_app` `Manifest::load` of a folder uses `project.json` (title, identifier, startScene, layers, platform fps); a broken template leaves the defaults. |
| M9-TS-2700 | Unit | `init` writes the default templates, a self-contained `tsconfig.json` and `types/platypus.d.ts` (M9-TSC-02), `src/main.ts`, and the resolved preview for a given user; the result builds. |
| M9-TS-2701 | Unit | `init` flags replace only their own fields. |
| M9-TS-2702 | Unit | `init` refuses to overwrite `project.json` without `--force`. |
| M9-TS-2703 | Unit | `init --icon` copies the icon; `.gitignore` gets `build/`, `types/` and `*.meta` once and only if it exists; a bad icon writes nothing. |
| M9-TS-2704 | Unit | A user without a full name gets the account name for first name and company. |
| M9-TS-2705 | Unit | `init --license` sets and validates the license, shown in the preview. |
| M9-TS-2710 | Integration | `package` resolves templates and the platform section into the payload's `project.json` (and the PE version info), the payload has a `package.json` with `UNLICENSED`; the app side reads it back without the user's information. |
| M9-TS-2711 | Integration | A non-private license copies its file next to the exe (and into `data/` when named), adds `Comments` to the PE and the npm license to the payload; `custom` without a file and a missing `licenseFile` are errors. |
| M9-TS-2720 | Unit | `GameConfig` reads `project.json` (title, identifier, `main`) before the `platypus` section; a template typo names file and line. |
| M9-TS-2721 | Unit | All 20 examples are found by their `project.json` (`dev.platypus.<name>`, company from the user), none has a `package.json`. |
| M9-TS-2722 | Unit | `build` warns once per empty metadata field naming the file; an omitted field is not a warning. |
| M9-TS-2723 | Integration | `package` warns about empty fields and about `company`/`copyright`/`license` still at their defaults, still packages, and is silent when all are given. |
| M9-TS-2724 | Integration | The `platypus-build` program: `build` and `package` print the empty-field warnings, `check` does not (`tools/platypus_build/tests/cli.rs`). |
| M9-TS-2725 | Unit | Games are found by `project.json` (or a `package.json` with a `platypus` section, the deprecated fallback), not by any `package.json`. |
| M9-LIC-01 | Integration | Every tracked source file (`.rs`, `.ts`, `.tsx`, `.js`, `.mts`, `.wgsl`, `.css`, `.py`, `.toml`, `.sh`) has `Copyright 2026 The Platypus Authors` and, on the next line, `SPDX-License-Identifier: Apache-2.0` within its first 4 lines (a check of that rule too), except the commented list of generated files, built fixtures and third-party ports; skipped without git (`tools/platypus_build/tests/spdx_headers.rs`). |
| M9-LIC-02 | Integration | `notices_are_current`: the committed `THIRD-PARTY-NOTICES.md` is what `platypus_notices` writes now from Cargo.lock and `hand-written.md`; skipped when `cargo metadata --offline` cannot run or a registry source is missing (`tools/platypus_notices/tests/current.rs`). |
| M9-LIC-03 | Unit | SPDX expressions: `OR` (and the old `/`) give alternatives, `AND` joins licences into each, parentheses and `WITH` are kept, malformed expressions fail. |
| M9-LIC-04 | Unit | Licence files are classified by name (`LICENSE-MIT`, `UNLICENSE`) or else by text (Apache with the LLVM exception, BSD-3 by its endorsement clause); a pointer file holds no licence; NOTICE / THIRD-PARTY files are notices. |
| M9-LIC-05 | Unit | Copyright lines are found (`Copyright (c) 2014 ...`, `(c) 2015 ...`, `\u{a9} ...`) but not the licence's own wording (`copyright notice`, `COPYRIGHT HOLDERS`, `[yyyy]`, `(c) You must retain`); each once. |
| M9-LIC-06 | Unit | `--check`'s comparison ignores CRLF and names the first differing line and the lines gone and added. |
| M9-LIC-07 | Unit | The tree from `cargo metadata` follows normal and build dependencies (not dev), lists registry crates only (not path ones), authors without e-mail, a crates.io link without a repository; a missing source is its own error. |
| M9-LIC-08 | Unit | A dual-licensed crate is listed once, under the preferred licence it ships a file for (MIT before Apache-2.0). |
| M9-LIC-09 | Unit | An `AND` expression lists the crate under each of its licences, with that licence's copyright lines. |
| M9-LIC-10 | Unit | MPL-2.0 crates say they are used unmodified from crates.io and where the source is. |
| M9-LIC-11 | Unit | An unknown licence, a GPL with no other choice and a crate with no licence file fail with the list; allow-listed ones pass (no file: the standard text and the Cargo.toml authors; unknown: its own section). |
| M9-LIC-12 | Unit | Identical licence texts (copyright lines, titles and layout aside) are printed once; each crate keeps its own copyright lines; other wordings of MIT/BSD get their own text, a fixed-text licence (Apache-2.0) never does. |
| M9-LIC-13 | Unit | NOTICE files and reviewed bundled licence files are included (skipped ones are not); an unreviewed licence file inside a crate fails. |
| M9-LIC-14 | Unit | `platypus-app --licenses` asks for the notices whatever else is on the line; the embedded text is the committed file (`crates/platypus_app`). |
| M9-LIC-15 | Integration | `platypus-app --licenses` prints the embedded notices and exits 0 without opening a window (`crates/platypus_app/tests/licenses.rs`). |
| M9-LIC-16 | Unit | `platypus-build package` writes the embedded `THIRD-PARTY-NOTICES.md` beside the exe; `--no-notices` leaves it out. |
| M9-ID-01 | Unit | A game without an `identifier` gets no Windows app identity: no app id, registration or icon file (`platypus_app` `identity.rs`). |
| M9-ID-02 | Unit | The registered app icon is the game's icon as a PNG of at most 256 px (aspect kept; pixels not matching the size fail), rewritten only when its bytes change. |
| M9-REN-01 | Unit | A game built before the rename to Platypus still runs: `build/game.irbundle` is a native bundle and reads like `game.pbundle` (the host logs a deprecation note when it falls back to it). |
| M9-REN-02 | Unit | The deprecated `package.json` fallback reads an `iron` section as well as `platypus` (`platypus` wins when both are there). |
| M9-REN-03 | Unit | Scene and prefab files saved with `"format": "iron.scene"` / `"iron.prefab"` still load. |
| M9-REN-04 | Unit | `import { .. } from "@iron/engine"` is erased like `@platypus/engine`. |
| M9-ICO-01 | Unit | The Platypus icon (`resources/icon/icon.png`, built into `platypus_core::icon::DEFAULT_PNG`) is a 1254 x 1254 PNG. |
| M9-ICO-02 | Unit | `write_ico` lists its sizes; `windows_res` writes a `.res` file of aligned entries: an empty first entry, 7 icons, the `MAINICON` group and a version block with `ProductName`. |
| M9-ICO-03 | Unit | The host's default window icon is 256 x 256 RGBA with transparent corners and an opaque middle. |
| M9-ICO-04 | Integration | `platypus-app.exe` (built by cargo, Windows MSVC) carries the `MAINICON` group, PNG icon images and `ProductName` = `Platypus`. |
| M9-ICO-05 | Unit | The default icon decodes and converts to an `.ico` with all seven sizes. |
| M9-ICO-06 | Unit | `package` of a game without an icon and with empty title and description gives the exe the Platypus icon (all seven sizes, the same 16 px image) and `ProductName` / `FileDescription` = `Platypus`; a game with its own icon keeps it (`M9-TS-2412`). |
| M9-API-900 | Unit | `format_fps` gives the integer rate as `N FPS` (36 frames in 0.25 s is `144 FPS`, zero time is `0 FPS`). |
| M9-API-901 | Unit | The rate rounds to the nearest integer. |
| M9-API-902 | Unit | `FpsCounter` closes a window once 0.25 s have passed and reports it; 100 FPS over 0.6 s gives two windows of `100 FPS`. |
| M9-API-903 | Unit | The rate is not smoothed: a fast window then a slow window shows the slow rate. |
| M9-API-904 | Unit | Before a first window closes (short screenshot runs) `text` shows the partial window. |
| M9-API-905 | Unit | The overlay is on by default and off in screenshot runs. |
| M9-API-906 | Unit | `PLATYPUS_FPS=0` and `platypus.fps: false` turn it off. |
| M9-API-907 | Unit | `--fps` / `--no-fps` override the defaults, the env and the manifest. |
| M9-API-908 | Unit | `FpsOverlay` draws commands for its text (and fewer for no text). |
| M9-API-909 | Unit | `--fps` and `--no-fps` parse. |
| M9-API-910 | Unit | `platypus.fps` is read from the manifest. |
| M9-API-911 | Integration | `platypus-app <fixture> --screenshot --frames 3 --fps` saves the file and the log has no errors (needs a GPU). |
| M9-API-912 | Integration | The same with `--no-fps`. |
| M9-API-913 | Unit | `Quality::default()` has vsync on; the `render.quality` op turns it off with a vSyncCount of 0 and leaving the argument out means the default (on). |
| M9-API-914 | Integration | Quality levels start with `vSyncCount` 1; a saved `platypus.quality` without `playerVSync` (older saves) is applied with the level's vsync, one with `playerVSync: true` keeps its `vSyncCount: 0`. |
| M9-API-915 | JS | `QualitySettings.vSyncCount` is 1 by default; an older save's vsync is ignored and a player's (`playerVSync`) is kept. |
| M9-API-916 | Unit | `FpsCounter::value` is the last closed window's unrounded rate (0 before one closed); the host publishes it as `Application.fps` whether or not the overlay is drawn. |
| M9-API-917 | Unit | `--crash-dialog <folder>` parses: the folder is the game, and the run is the crash dialog's (not the editor's or a packaged game's). |
| M9-API-919 | Integration | A fault in a local (not exported) compiled function is reported: the log names it (`near crashHere+..`) and a crash report is saved naming it. Only exported functions were known before, so a fault in one laid out before them was taken for a driver's: no report and no dialog (`tests/crash_report.rs`, Windows, needs a GPU). |
| M9-API-920 | Integration | A panic inside a host function the compiled game called (which aborts the process: it cannot unwind) saves a crash report with the panic's message and backtrace, as a fault does (`tests/crash_report.rs`, Windows). |
| M9-API-921 | Integration | A stack overflow in compiled code (endless recursion) saves a report: the reason, the function and line, and the call stack with the recursion as one counted run (`(x20000)`), written from a new thread because the overflowed one has no stack left (`tests/crash_report.rs`, Windows). |
| M9-API-922 | Unit | The DevTools server's WebSocket handshake answers RFC 6455's worked example, and its base64 pads like the standard (`cdp.rs`). A whole session (break on start, conditional breakpoint, locals, evaluate, step) was checked by hand against the release host with a raw WebSocket client. |
| M9-API-918 | Unit | The crash dialog reads the game and the reason from a crash report, with defaults when they are missing. |
| M9-VSP-01 | Unit | The startup video-settings prompt: the command line (`--video-settings-prompt` / `--no-video-settings-prompt`) wins over the project's `videoSettingsPrompt` (a packaged game's build argument is already in it); off by default (`video_prompt::should_prompt`). |
| M9-VSP-02 | Unit | It is shown once (`platypus.videoSettings.chosen` in prefs, as a bool or the engine's number) and never in screenshot or bench runs, unless forced by the command line. |
| M9-VSP-03 | Unit | The dialog's answer (its PlayerPrefs) becomes the engine's `platypus.display` and `platypus.quality` (the level with `vSyncCount` and `playerVSync: true`; per-setting changes kept only on the same level) and marks the prompt answered; missing answers are no choice. |
| M9-VSP-04 | Unit | A fixed-size game (`display.resizable: false`) gets no mode or resolution rows (`RESIZABLE` false) and its answer leaves `platypus.display` alone; the manifest's default level and vsync on start the dialog. |
| M9-VSP-05 | Unit | The dialog starts from the saved level and the player's saved vsync; an older save's vsync does not count. |
| M9-VSP-06 | Unit | `platypus.videoSettingsPrompt` is read from the manifest (`Manifest`), unset by default; `project.json` keeps it through `to_json`. |
| M9-VSP-07 | Unit | `--video-settings-prompt`, `--no-video-settings-prompt` and `--video-settings-dialog <folder>` parse. |
| M9-VSP-08 | Unit | `platypus-build package --video-settings-prompt` / `--no-video-settings-prompt` set `videoSettingsPrompt` in the exe's embedded `project.json` over the project's; without the argument the project's value (or none) is kept. |
| M9-VSP-09 | Integration | `platypus-app <game> --screenshot out.png --video-settings-prompt` saves the dialog's picture (its own UI-only window, 600 x 500 logical pixels), not the game's (needs a GPU). |
| M9-VSP-10 | Unit | The d-pad (`Input::Navigate`) reaches the focused element as an arrow key's `keydown` first; preventing it keeps focus (a list box moves its selection), else focus moves as before (`web_ui_dom` tests/navigation.rs). |
| M9-VSP-11 | Bun | The prompt's resolution list: the monitor's modes de-duplicated and sorted largest first (rates only for exclusive fullscreen, windows only below the monitor's size); the saved size is selected, else the nearest (`video_prompt_sizes.test.ts`). |
| M9-VSP-12 | Unit | Windows show the game's title and icon: `Manifest::window_title` is the title, else the name, else "Platypus"; `window_icon` is the project's icon, else Platypus's (the main window and the prompt share them). The prompt's folder names its window after the game, carries its icon (`icon.png`: the title bar and taskbar only, no image in its UI) and is a fixed 600 x 500 (`resizable: false`: no resize edges or maximize button). |
| M9-VSP-13 | Unit + Bun | `subtitle` in `project.json`: optional, takes templates, an empty one is none and gets no warning; `Manifest::subtitle` (empty when unset) reaches `__platypus_info.app.subtitle` and `Application.subtitle`; the prompt's header shows it under the title only when set (`headerLines`). |
| M9-VSP-14 | Unit | A host dialog (`Lifecycle::set_modal`) pauses the game even with `runInBackground`, reports it, and resumes it with the paused time; screenshot runs never pause. |
| M9-VSP-15 | Unit | `Application.showVideoSettings()` queues a `ShowVideoSettings` request; `video_settings_changed` runs the `onVideoSettingsChanged` listeners until `offVideoSettingsChanged`. |
| M9-VSP-16 | Unit | A choice applied in a running game maps to the window's settings (`Choice::display`: exclusive size and rate, borderless, the window size kept; none for a fixed-size game); the dialog a running game opens says Apply / Cancel (`STARTUP` false), the startup one Play / Quit. |
| M9-APP-01 | Unit | `--force` is no longer an option (a parse error) (`platypus_app`). |
| M9-APP-02 | Unit | A QuickJS bundle (`build/game.js`, a `.js` file) is refused with a pointer to `platypus-build build`; native bundles run. |
| ~~M9-APP-03~~ | Integration | `platypus_app` on a QuickJS bundle without `--force` (`--screenshot`) exits non-zero, writes no screenshot and logs the deprecation message naming `--force` and `platypus-build build` (`crates/platypus_app/tests/quickjs_deprecated.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-APP-04~~ | Integration | The same with `--force` runs, saves the screenshot and logs the deprecation note exactly once. (removed 2026-10-28: QuickJS removed) |
| ~~M9-APP-05~~ | Integration | A native game (a bare `.ts` source) runs without `--force` and logs no deprecation note. (removed 2026-10-28: QuickJS removed) |
| M9-APP-06 | Unit | A game folder with only an old `dist/` build is refused with an error naming `dist/`, `build/` and `platypus-build build`; with `build/game.pbundle` it resolves to that bundle. |
| M9-BEN-01 | Unit | `platypus-app --bench`: a bench file becomes segments of timed platform events (keys held, clicks, `clickText`, `count`/`every` repeats, unknown kinds refused), and frame stats give fps, median, p99, worst and the script share (`crates/platypus_app/src/bench.rs`). |
| M9-BEN-02 | Unit | `platypus-build bench` writes the summary table with speed-ups, marks games the base branch lacks as n/a, and keeps hand-written text around the generated part of `docs/benchmarks.md`. |
| M9-BEN-03 | Integration | `platypus_app game.ts --bench --bench-input spec.json` runs a native game with no window (offscreen target, fake platform), the scripted keys reach it, and the JSON report has the segments, frame counts, fps and start-up time (needs a GPU; `crates/platypus_app/tests/bench_smoke.rs`). |
| M9-BEN-04 | Unit | A bench file's presses and releases of Ctrl / Shift / Alt / the Windows key are each followed by the modifier state, as a window sends it, so the UI sees Ctrl+Z (`crates/platypus_app/src/bench.rs`). |
| M9-TS-3388 | Integration | Compiled `UiScale.height` / `fit` / `fixed` reach the host's mode (`ui_scale::current`), a zero factor is ignored (`tools/platypus_ts_tests/tests/engine_api/facade.rs`, `bench/facade.ts`). |
| M9-TS-3500 | Integration | Type guards: `(x): x is T` returns a boolean, `filter` with one keeps `T`s, `asserts v` returns nothing (`tools/platypus_ts_tests/tests/lang/editor_gaps.rs`; the IDs 3400..3499 stay with the dynamic-values plan). |
| M9-TS-3501 | Integration | A union of object literal types: `"file" in s` tells the members apart (a string or object field some variant lacks is there while set), an object literal takes the member its keys name. |
| M9-TS-3502 | Integration | Type arguments from the context: a generic call's expected result types a closure's body (`useMemo(() => ({ .. }))`), an object argument's plain properties fix `T` before its closures are typed (`TreeView<T>`), a bare generic interface takes its defaults. |
| M9-TS-3503 | Integration | `Record<K, V>` keyed by `Exclude<U, X>` and by an interface property's type (`Thing["kind"]`). |
| M9-TS-3504 | Integration | `{ ...f, [key]: !f[key] }` with `key` a union of field names; `obj[k]` with `k` a `const` of literals (a conditional of a literal and an interface field). |
| M9-TS-3505 | Integration | `new Map(pairs)` from an array of pairs that is not a literal; template parts that are conditionals of different types (`${n > 999 ? "999+" : n}`). |
| M9-TS-3506 | Integration | A union of interfaces with a tag: a field all members have, tag narrowing after an early `return`, an object literal or spread taking its member, `JSON.stringify` writing the member. |
| M9-TS-3507 | Integration | A defaulted literal-union closure parameter left out through an interface's optional one, `const` arrows of a block calling each other, `Error.stack` (the first line), `Promise.resolve` / `reject` typed by the context. |
| M9-TS-3508 | Unit | A bare generic interface's `T = unknown` default compiles with `T` the dynamic value, as with a type argument; `never` is a clear error with the line (`tests/lang/editor_gaps.rs`). |
| M9-TS-3520 | Integration | `currentTarget` is the element whose handler runs, pointer capture through it (`setPointerCapture(e.pointerId)`) becomes the host's node commands, and `defaultPrevented` reads the event as it is now, also in outer handlers (`tests/ui/ui.rs`, `bench/ui.ts` `CaptureBox`). |
| M9-TS-3521 | Integration | A function component's `ref` prop (`Ref<T>`, React 19) is filled by `useImperativeHandle` (one without a ref renders too); a `"a" \| "b" \| null` state starts null and keeps each tag (`bench/ui.ts` `Picker`). |
| M9-API-1647 | Unit | `Camera.worldToScreenPoint` inverts `screenToWorldPoint` (perspective and orthographic, a camera in half the window), `screenPointToRay` starts on the near plane through the point, `pixelRect` is `rect` in UI pixels (`camera.rs`). |
| M9-TS-3510 | Integration | A `string \| undefined` compared with string literals, also after `JSON.parse` into an interface with optional keys (`tests/lang/editor_gaps.rs`). |
| M9-TS-3511 | Integration | `return bad()` where `bad` returns `null` (typed `null`) and sets a flag: the call still runs (it was replaced by the null it gives). |
| M9-TS-3512 | Integration | A closure inside a callback passed at the top level shares the callback's variables; a generic call's object literal argument takes the type an earlier argument fixed (`eq(range, { .. })`); `filter` with a guard picks members out of a union of interfaces. |
| M9-TS-3513 | Integration | Generic classes and functions and destructuring assignment to existing variables compile and run (settles `docs/platypus-ts.md`, which listed them as unsupported). |
| M9-TS-3514 | Integration | `f?.(x)` on a callback that is left out does nothing, also when a closure captured `f` (a destructured optional prop, as the editor's `VirtualList` row handler) and when its result is used (`undefined`). The call of a plain identifier skipped the guard and the editor crashed on a click in the Hierarchy. |
| M9-TS-3515 | Integration | Reversing an empty array (no storage yet) leaves it empty; `ts_rt_arr_reverse` made a slice over a null pointer (a debug build's check aborted the editor). |
| M9-TS-3522 | Integration | A state setter, an updater and a reducer's `dispatch` kept past their component's unmount do nothing (React's behaviour) instead of aborting on "a hook slot that is gone"; while mounted they still re-render (`bench/ui.ts` `Late`). |
| M9-TS-3523 | Unit | A program with forty types and one generic promise function lowers only the `then` copies it calls (the per-type promise helpers are lowered on demand, and the program's own types are not paired with each other), so the editor's object stays small (`tools/web_ui_ts/src/lib.rs`). |
| M9-TS-3524 | Integration | `cond && f()` / `cond \|\| f()` with a void `f`, as an arrow's body or a statement, runs `f` when it should (it was dropped: the editor's dialog buttons did nothing) (`tests/lang/editor_gaps.rs`). |
| M9-TS-3525 | Integration | `PlatypusStyle["position"]` (and `"left"`, `"width"`, `"flexDirection"`, `"cursor"`, `"flexGrow"`) types values that reach the style: an absolute and a relative box lay out as CSS says; `PlatypusStyle["nope"]` is an error with the line (`tests/ui/ui.rs`, `bench/ui.ts` `Placed`). |
| M9-TS-3526 | Integration | `Iface["k"]`, `Alias["k"]` over a type literal (a literal-union property too), nested `A["b"]["c"]`, `typeof x["k"]`, `typeof a.b.c` and `Record<Shape["kind"], V>` (`tests/lang/indexed.rs`). |
| M9-TS-3527 | Integration | Tuples: `T[0]` is that element's type, `T[number]` the union of the elements' types, `T["length"]` a number; `(typeof arr)[number]` the element type. |
| M9-TS-3528 | Integration | `T["a" \| "b"]` and `T[keyof T]` over fields of different types are the union of their types (gap T8); `o[k]` with `k` such a union reads into that union. |
| M9-TS-3529 | Integration | `T[K]` in generic code: `get(o, "x")` is a copy per key, so it returns `T["x"]` (also with written type arguments and a literal-union key); a generic alias `Get<T, K>`, `T["id"]` of a type parameter, a generic method `read<K extends keyof T>(k: K): T[K]`. |
| M9-TS-3530 | Unit | Indexed access errors name the line and the cause: a missing property, a tuple position past the end, a key parameter whose argument is a `string`, `typeof` of a missing property, writing through a key that names fields of different types. |
| M9-TS-3531 | Integration | `new Set(cond ? set : [])`, `new Set(cond ? [] : set)`, `new Map(cond ? [] : map)` and a typed `new Set<T>(cond ? set : [..])`: the arms may be a collection and an array (any iterable); the test runs once and only the arm taken is read (`tests/lang/editor_gaps.rs`). |
| M9-TS-3533 | Integration | `useState(name)` is a lazy initialiser only when `name` there is a function: a local value named like a top-level function is the first value itself (it was called, a compile error), a local arrow and a top-level function are called (`tests/ui/ui.rs`, `bench/ui.ts` `shadowApp`). |
| M9-TS-3534 | Unit | `compile_for_target`: a position-independent object differs from the default one and still exports `ts_<prefix><name>`; on x86-64 Linux the `x86_64-unknown-linux-musl` object is the host's byte for byte; an unknown triple is an error. |
| M9-TS-3535 | Unit | Only a line-leading `function setTimeout` (or `export function setTimeout`) of the program replaces the timer prelude; the words inside a string (a bundled doc) don't (web-ui `web_ui_ts/src/lower/prelude.rs`). |
| M9-TS-3536 | Unit | A compiler extension's `dts_members` are added to the engine classes it names in `platypus.d.ts` (a test extension adds `tag` to a class with a `gameObject`); with no extension nothing is added (web-ui `web_ui_ts/src/types_dts.rs`). |
| M9-TS-3537 | Integration | A union inside a union is flattened: an array literal, a string, a number and an object literal go where `Key \| Range` is expected (`Key` itself a union), also as an optional parameter, and equal bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3538 | Integration | `JSON.parse` into a union picks the member of the JSON value's kind (numbers, strings, arrays, inside arrays and object fields) and `null` for a nullable union; the values stringify back as bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3539 | Unit | Guard: typed code (`fixtures/sim.ts`, `examples/arcade`) compiles to the same IR and object code as before dynamic values (FNV-1a hashes in `bench/dynamic_guard.json`; `PLATYPUS_UPDATE_GUARD=1` rewrites them) (`platypus_ts_tests/tests/lang/dynamic.rs`). |
| M9-TS-3540 | Integration | Box and unbox round trips of numbers, strings, booleans, bigints, objects and arrays through `any`, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3541 | Integration | `typeof` of every kind of dynamic value, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3542 | Integration | Truthiness of dynamic values, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3543 | Integration | `null` vs `undefined` through `any`, `??`, `== null`, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3544 | Integration | Strict equality between dynamic values, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3545 | Integration | `typeof` narrowing of `any` / `unknown`, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3546 | Integration | `instanceof` narrowing of `any` / `unknown`, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3547 | Integration | String conversions of dynamic values (templates, `String()`, `+ ""`, Errors through `toString()`), equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3548 | Integration | `x as any` and back to a typed value, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3549 | Integration | `any` parameters, returns and fields, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3550 | Integration | `any[]` arrays, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3551 | Integration | A mixed `unknown[]` walked with `Array.isArray` and `typeof`, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3552 | Integration | `catch` of thrown non-Error values (strings, numbers, objects, `undefined`), equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3553 | Integration | `catch (e: unknown)` of an Error, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3554 | Integration | `finally` passes thrown and returned values through, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3555 | Integration | Untyped `JSON.parse` gives a dynamic value, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3556 | Integration | Dynamic JSON round trips and pretty printing (JavaScript key order), equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3557 | Integration | Dynamic `JSON.parse` syntax errors with JSC's texts, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3558 | Integration | A property read of `undefined` throws JSC's `undefined is not an object` text, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3559 | Integration | Optional chaining and indexing on `any`, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3560 | Integration | `Record<string, any>`: get, set, `in`, `for..in`, `Object.keys`, stringify as an object, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3561 | Integration | `Record<string, unknown>` from JSON, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3562 | Integration | Generics with `any` type arguments, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3563 | Integration | `JSON.stringify` of other dynamic values, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3564 | Integration | Dynamic values kept in maps, sets and arrays, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3565 | Integration | Boxing `boolean[]` and `(number | null)[]` (copies), equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3566 | Integration | `new Array<any>(n)` slots are `undefined`, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3567 | Integration | `any` in class fields and in typed JSON, equal to bun's (`platypus_ts_tests/tests/lang/dynamic.rs`, `bench/dynamic_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3568 | Unit | A dynamic value of the wrong kind at a typed boundary (assignment, argument, return, `as T`) is a `TypeError` (`tests/lang/dynamic.rs`). |
| M9-TS-3569 | Unit | A typed `JSON.parse` of a dynamic shape still validates (`tests/lang/dynamic.rs`). |
| M9-TS-3570 | Unit | `catch` binds a dynamic value only when the program throws a non-Error; otherwise `(e as Error)` keeps the Error pointer (`tests/lang/dynamic.rs`). |
| M9-TS-3571 | Unit | What dynamic values don't do yet (arithmetic, reading fields of typed objects, loose `==`; calls and `for..of` came with P3) is a plain error (`tests/lang/dynamic.rs`). |
| M9-TS-3572 | Unit | Dynamic word encodings: undefined 0, null 2, false 6, true 7, numbers offset by 2^49, objects as pointers (web-ui `web_ui_rt/src/dynv.rs`). |
| M9-TS-3573 | Unit | Runtime `typeof`, truthiness and strict equality of dynamic words (web-ui `web_ui_rt/src/dynv.rs`). |
| M9-TS-3574 | Unit | The collector traces dynamic words and skips non-object words (web-ui `web_ui_rt/src/dynv.rs`). |
| M9-TS-3575 | Unit | Dynamic JSON parse and stringify in JavaScript key order (web-ui `web_ui_rt`). |
| M9-TS-3576 | Unit | Boxed closures called through `any` with every argument kind (numbers, strings, booleans, null, objects, arrays, closures, `any`, mixed `any[]`) and a void result (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3577 | Unit | A call through `any` with missing arguments (undefined, an optional parameter) and extra ones (ignored) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3578 | Unit | `any` to a function type: the same closure for its own signature, an adapter for another; adapters boxed again and passed to typed code (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3579 | Unit | Closures through `any` keep their captured variables after the creating scope returned (counters, a shared record of functions, loop variables) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3580 | Unit | Recursion and mutual recursion through functions held in a `Record<string, any>` (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3581 | Unit | Exceptions thrown through dynamic calls (nested, rethrown, from a callback of a builtin method) are caught outside (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3582 | Unit | The WebAssembly API shape: typed closures in `Record<string, unknown>` called after an `as` cast, nested import records, a direct `any` call (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3583 | Unit | Methods of class instances through `any`: overrides, `this`, chained calls, a method read as a value (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3584 | Unit | Function-typed fields of interfaces, plain objects from `JSON.parse` and `Record` values called as methods through `any` (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3585 | Unit | String methods through `any` (trim, case, search, slice, substring, charAt, at, repeat, pad, split, replace, concat) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3586 | Unit | String methods through `any` on empty strings, non-ASCII and astral text, negative and out-of-range indices, limits (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3587 | Unit | Mutating array methods through `any` (push, pop, shift, unshift, reverse) on number, string and `any[]` arrays and empty ones (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3588 | Unit | Array callback methods through `any` (map, filter, forEach, reduce, some, every, find, findIndex, findLast, findLastIndex) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3589 | Unit | Array query methods through `any` (indexOf, lastIndexOf, includes with NaN, at, slice, join, concat) on empty arrays; keys / values / entries in `for..of` (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3590 | Unit | `reduce` of an empty array with no initial value through `any` is JSC's `TypeError` (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3591 | Unit | `Map` and `Set` methods through `any` (get, set, has, delete, size, keys, values, entries, forEach, add, clear) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3592 | Unit | Number, boolean and function methods through `any` (toFixed, toString with a radix, call, apply) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3593 | Unit | `for..of` over `any`: number, string and `any[]` arrays, strings by code point, maps, sets, empty arrays, an array growing in the loop (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3594 | Unit | `for..of` over a non-iterable `any` (null, undefined, a number, a boolean, a plain object) is JSC's `TypeError` (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3595 | Unit | Calling a non-function through `any` (a value, a missing or non-function method, a nullish receiver, a bad callback) gives JSC's message (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3596 | Unit | Optional calls on `any` (`f?.(x)`, `o?.m(x)`) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3597 | Unit | Twenty thousand dynamic calls with closures kept in an `any[]` and array callbacks, checksum (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3598 | Unit | GC: boxed closures and their captured arrays reachable only through a record, an `any[]`, an `any` field and a map value survive many collections (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3599 | Unit | GC: adapter closures (an `any` cast to another signature) survive collections (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3600 | Unit | GC: arguments of a dynamic call in the caller's frame slots survive a collection the callee's unboxing triggers (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3601 | Unit | GC: 10^5 iterations boxing, calling and allocating through `any`, checked results (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3602 | Unit | 10^6 dynamic calls, checksum (a correctness check, no timing) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3606 | Unit | Typed `m.set(key, value)` keeps a new key string rooted while making the value collects (a GC bug the dynamic tests found) (`tests/lang/dynamic_calls.rs`, `bench/dynamic_calls_cases.ts`, bun-compared, normal / stress / no-GC). |
| M9-TS-3603 | Unit | A host calls a closure a script boxed into `any` with dynamic arguments (`web_ui_rt::dynv_call::call`): results, thrown errors, a non-function (`tests/lang/dynamic_calls.rs`). |
| M9-TS-3604 | Unit | 2*10^5 dynamic calls that allocate leave the live heap where it was after a collection (`tests/lang/dynamic_calls.rs`, `gc_stats`). |
| M9-TS-3605 | Unit | Spreading arguments into a call of a dynamic value is a plain compile error (`tests/lang/dynamic_calls.rs`). |
| M9-TS-3607 | Unit | Guard: a typed program of closures, callbacks, method calls and `for..of` (`fixtures/guard_typed.ts`) compiles to the same IR and object code with the code for calls through `any` (`tests/lang/dynamic.rs`). |
| M9-TS-3608 | Unit | Runtime: values named as in JSC messages, a never-boxed closure refused, builtin string / array methods by name, typed arrays keep their element type (web-ui `web_ui_rt/src/dynv_call.rs`). |
| M9-TS-3609 | Unit | Deliberate differences of calls through `any`: typed arrays and maps keep their element type, detached methods keep `this`, a function value made elsewhere checks argument types (a closure literal written where `any` takes it runs as JavaScript does since ts-lang f55fa51) (`tests/lang/dynamic_calls.rs`). |
| M9-TS-3610 | Unit | Bytes at the boundary: `&[u8]`, `&mut [u8]`, `Vec<u8>` and `ts_api::Bytes` are manifest type `bytes`, declared `Uint8Array`; the shims read and write a typed array in place, a null array is empty (web-ui `ts_api/tests/strings.rs`). |
| M9-TS-3611 | Unit | A compiled program's `Uint8Array` is read (`&[u8]`) and written (`&mut [u8]`) in place by a host function; a `subarray` or `ArrayBuffer` view passes its window (`tests/lang/bytes.rs`). |
| M9-TS-3612 | Unit | A `Vec<u8>` result is a new `Uint8Array`; a `Vec<u8>` parameter is a copy; an optional one left out is empty (`tests/lang/bytes.rs`). |
| M9-TS-3613 | Unit | `ts_api::Bytes` kept by the host comes back as the same object (`===`); writes on either side are seen by the other; host-made arrays work alike (`tests/lang/bytes.rs`). |
| M9-TS-3614 | Unit | Arrays kept only by the host survive collections (stress, normal, off), and host-made results in a 2000-step loop keep the checksum (`tests/lang/bytes.rs`). |
| M9-TS-3615 | Unit | The generated declarations say `Uint8Array` for every kind of bytes parameter and result (`tests/lang/bytes.rs`). |
| M9-TS-3720 | Unit | A closure inside a variable's own initializer can name it (`const id = watch(() => clear(id))`): number, string and class-instance results, run later (`tests/lang/const_closure.rs`). |
| M9-TS-3721 | Unit | The same with a type annotation and with `let` (`tests/lang/const_closure.rs`). |
| M9-TS-3730 | Unit | `instanceof` of each typed array constructor and `Buffer.isBuffer` on typed and `any` values (a `Buffer` is a `Uint8Array`, subarray views keep their kind), narrowing an `any` to the typed array; bun-compared (`tests/lang/byteapis.rs`, `bench/bytes_cases.ts`; 3730..3745 likewise, in normal, GC-stress and GC-off modes). |
| M9-TS-3731 | Unit | `TextEncoder.encode` / `encodeInto` (lone surrogates as U+FFFD, whole characters only). |
| M9-TS-3732 | Unit | `TextDecoder` basics: utf-8, BOM stripped or kept (`ignoreBOM`), malformed bytes repaired, utf-16le, windows-1252 (`latin1` label), no argument. |
| M9-TS-3733 | Unit | `TextDecoder` `fatal` throws `TypeError`, an unknown label `RangeError`, labels are trimmed and case-folded. |
| M9-TS-3734 | Unit | `TextDecoder` `{ stream: true }`: UTF-8 and UTF-16LE characters split at every byte, the BOM of a streamed first chunk, a cut character at the end replaced on flush. |
| M9-TS-3735 | Unit | `atob` / `btoa`: padding, whitespace, missing padding, every malformed form is an `InvalidCharacterError`. |
| M9-TS-3736 | Unit | `Uint8Array.from` (arrays, typed arrays, strings with a map function), `of`, `Float32Array.from(xs, fn)`, `Array.from(typed)`. |
| M9-TS-3737 | Unit | ES2025 `toBase64` (alphabet, `omitPadding`), `toHex`, `fromBase64` (alphabet, `lastChunkHandling`), `fromHex`, `setFromBase64`, `setFromHex` with their `SyntaxError`s. |
| M9-TS-3738 | Unit | `Buffer.from(text, encoding)` / `toString(encoding, start, end)` for utf8, utf16le, ucs2, latin1, binary, ascii, hex, base64, base64url, lenient hex / base64 input, `byteLength`, `isEncoding`, lone surrogates. |
| M9-TS-3739 | Unit | `Buffer` reads and writes of every width and endianness (`UInt8` .. `Double`, `BigInt64`, `UIntLE(.., 5)`), the `Uint` aliases and the returned offsets. |
| M9-TS-3740 | Unit | The `RangeError` texts of Node for bad offsets, values out of range (ints, bigints, wide ints), sizes, `swap16`; `TypeError` for an unknown encoding. |
| M9-TS-3741 | Unit | `Buffer` `equals` / `compare` / `concat` / `indexOf` / `lastIndexOf` / `includes` (string, number, buffer) / `fill` / `alloc` fills / `slice` and `subarray` views / `copy` / `toJSON` / `write` / `swap*` / string conversion / `Buffer.from(ArrayBuffer, offset, length)` shares memory. |
| M9-TS-3742 | Unit | `Blob` made of strings, typed arrays and blobs: `size`, `type` (lower-cased, invalid types empty), `slice` with negative indices. |
| M9-TS-3743 | Unit | `Blob` `text()` / `arrayBuffer()` / `bytes()` return promises. |
| M9-TS-3744 | Unit | Buffers and views kept only through other buffers, `any` slots and arrays across collections. |
| M9-TS-3745 | Unit | 20000 encode / decode / `Buffer` round trips with a checksum. |
| M9-TS-3746 | Integration | A conditional with arms of different types beside a string in `+` / `+=` is the text of the arm taken, as in a template: on the right, on the left, chained, nested, narrowed (`b === null ? "null" : b.length`), after `+=`; each operand runs once, left first (`tests/lang/editor_gaps.rs`; WAPI-AUD-11 needed it). |
| M9-TS-3747 | Integration | Beside a number, a conditional of a string and a number in `+` (an error in `tsc`) is a sum or a concatenation by the arm taken, as in JavaScript (`tests/lang/editor_gaps.rs`; a compile error before ts-lang merge-all made the conditional a union). |
| M9-TS-3700 | Unit | ts-lang `jshost.rs`: an `EventEmitter` a constructor function builds on, or whose subclass another file extends, becomes a constructor function that holds the emitter. |
| M9-TS-3701 | Unit | ts-lang `jshost.rs`: each `require` of one `const a = require(..), b = require(..)` becomes a statement of its own. |
| M9-TS-3775 | Integration | ts-lang `tests/regress/js_programs.rs`: plain JavaScript programs print what JavaScriptCore prints (iterators left early, causes and thrown conversions, `Intl` at run time and its units, a `var` its own initialiser names, luxon's shapes). |
| M9-TS-3776 | Integration | ts-lang `tests/regress/js_modules.rs`: classes extend classes of other CommonJS and ES files, over `Map` and `Set` too. |
| M9-TS-3777 | Integration | ts-lang `tests/regress.rs`: awaiting a value of type `any` works beside promises of every type the program has (`void[]`, `(boolean \| null)[]`, `(string \| number)[]`, maps). |
| M9-TS-3778 | Integration | ts-lang `tests/regress.rs`: arrays of every element type (unions, nullable booleans, `null`, `void`, nested) read right through `any`. |
| M9-TS-3779 | Integration | ts-lang `tests/regress/cells.rs`: 27 value types read, compared, converted back, written, pushed and awaited through `any` print what bun prints (146 cells; those that do not yet are in `through_any.known`, which may only shrink). |
| M9-TS-3780 | Integration | ts-lang `cells.rs`: an array of every element type changed through `any` or `any[]` is the caller's array (476 cells). |
| M9-TS-3781 | Integration | ts-lang `cells.rs`: a promise of every value type, written directly or by an alias, reads right through `any` in every way it can settle (511 cells). |
| M9-TS-3782 | Integration | ts-lang `cells.rs`: library code is there when its name is computed or aliased, and the program's own names win (106 cells). |
| M9-TS-3783 | Unit | ts-lang `tests/size.rs`: library names in comments and strings, and the number of promise types, cost no more object code than their limits, which only go down. |
| M9-TS-3784 | Unit | ts-lang `tests/size.rs`: 160 promise value types cost under 2,000 bytes of object code each, and the second 80 what the first 80 did. |
| M9-TS-3785 | Integration | ts-lang `promises.rs`: `Promise<void>`, `Promise<undefined>` and an alias read `undefined` through `any`, `all`, `race` and `then`, also under GC stress. |
| M9-TS-3786 | Integration | ts-lang `promises.rs`: `then` gives a promise of whatever its callback returns (object literals, arrays, generic values) with no type written. |
| M9-TS-3787 | Integration | ts-lang `promises.rs`: `instanceof Promise` and `typeof d.then` hold for promise types made after the question was compiled. |
| M9-TS-3788 | Integration | ts-lang `promises.rs`: 6,000 async calls in a row and 200 at once reuse the stacks of the finished ones. |
| M9-TS-3789 | Integration | ts-lang `promises.rs`: a virtual call and a dynamic `instanceof` reach copies of a generic subclass made after they were compiled. |
| M9-TS-3790 | Unit | ts-lang `lib.rs`: the body of an async function is named after it in a stack, also when a type argument holds an arrow type. |
| M9-TS-3791 | Integration | ts-lang `promises.rs`: the promise prelude shares no helper name with `Intl`'s. |
| M9-TS-3792 | Integration | ts-lang `promises.rs`: a method, getter or `constructor.name` with one implementation when compiled reaches generic subclasses made later, also below an abstract class and when two classes had the same implementations. |
| M9-TS-3793 | Integration | ts-lang `promises.rs`: `String(x)` uses a `toString()` that only classes below the static one have, whenever they are made. |
| M9-TS-3794 | Integration | ts-lang `containers.rs`: an array through any is the same array: identity, and writes seen from both sides. |
| M9-TS-3795 | Integration | ts-lang `containers.rs`: a typed array where `any[]` is written is the caller's array. |
| M9-TS-3796 | Integration | ts-lang `containers.rs`: a value a typed array cannot hold is a `TypeError` and changes nothing. |
| M9-TS-3797 | Integration | ts-lang `containers.rs`: a map, record or set through any is read and written where it is. |
| M9-TS-3798 | Integration | ts-lang `containers.rs`: length changes and holes through any are the typed array's own. |
| M9-TS-3799 | Integration | ts-lang `containers.rs`: iterating an array through any sees what is written meanwhile. |
| M9-TS-3800 | Integration | ts-lang `containers.rs`: a tuple through any reads as a list. |
| M9-TS-3801 | Integration | ts-lang `containers.rs`: two names for one array keep one array under collection (unions, records; GC stress). |
| M9-TS-3802 | Integration | ts-lang `containers.rs`: an object array through any takes its objects and plain ones of its shape (GC stress). |
| M9-TS-3803 | Integration | ts-lang `containers.rs`: an optional string union left out of a plain object is absent. |
| M9-TS-3804 | Integration | ts-lang `js_programs.rs` `keys`: keys of every type on arrays, strings and objects, accessors and read-only properties beside plain ones, numbers as text, as JavaScriptCore prints them. |
| M9-TS-3805 | Integration | ts-lang `regress.rs`: a constructor function stays a class beside a `for..in` its objects cannot reach, and lists its prototype's methods where they can. |
| M9-TS-3806 | Unit | ts-lang `uses.rs`: only a name that resolves to nothing in the program is a use, not a word in a comment or string. |
| M9-TS-3807 | Unit | ts-lang `uses.rs`: a name the text binds is its own only where it is in scope. |
| M9-TS-3808 | Unit | ts-lang `uses.rs`: types and imports are uses. |
| M9-TS-3809 | Unit | ts-lang `uses.rs`: syntax that needs library code is read off the tree. |
| M9-TS-3810 | Unit | ts-lang `uses.rs`: a statement run for what it does is told from a declaration. |
| M9-TS-3811 | Unit | ts-lang `library.rs`: a name brings its declaration and what that uses, no more. |
| M9-TS-3812 | Unit | ts-lang `library.rs`: a member name brings its facade functions; the program's own declaration wins. |
| M9-TS-3813 | Integration | ts-lang `regress/library.rs`: a word in a comment, a string, a key or a longer word brings no library. |
| M9-TS-3814 | Integration | ts-lang `regress/library.rs`: a name the program binds is its own. |
| M9-TS-3815 | Integration | ts-lang `regress/library.rs`: asking about a built-in (`typeof`) takes nothing. |
| M9-TS-3816 | Integration | ts-lang `regress/library.rs`: a built-in is a value with its statics. |
| M9-TS-3817 | Integration | ts-lang `regress/library.rs`: a key made at run time finds the globals of the language. |
| M9-TS-3818 | Integration | ts-lang `regress/promises.rs`: waiters go on in the order JavaScript says (settled or not, several on one promise, functions with no `await`, rejections, generators, more coroutines than are kept), also with the collector run at every allocation. |
| M9-TS-3819 | Integration | ts-lang `regress/dynamic_calls.rs`: a method called through `any` is the object's own (overridden, rest parameters, reentrant, throwing, read as a value, bound), also with the collector run at every allocation. |
| M9-TS-3820 | Integration | ts-lang `regress/promises.rs`: a `Promise<void>` passed for a `Promise<T>` fixes `T` to void (an async handler with fewer parameters than the type). |
| M9-TS-3821 | Unit | ts-lang `lower/facade.rs`: the top-level code of a facade marked `facade-when` runs for a program that says a word of it with no import, each kind of word; not for a type where `Name(` is asked, nor for a word only the library says. |
| M9-TS-3822 | Integration | ts-lang `regress/dynamic_calls.rs`: a property of an untyped object is found whatever was done to it (other shapes, deleted and added again, grown, frozen, sealed, accessor, read-only, inherited, behind a proxy; an accessor in a program that has a proxy), also with the collector run at every allocation. |
| M9-TS-3823 | Integration | ts-lang `regress/standard.rs` (programs in `regress/standard/`, from test262 failures): an operator on dynamic values that turn out to be bigints works on bigints. |
| M9-TS-3824 | Integration | ts-lang `regress/standard.rs` (programs in `regress/standard/`, from test262 failures): an argument that is `undefined`, or left out, takes the default (typed code too); plain JavaScript may pass fewer or more arguments than declared. |
| M9-TS-3825 | Integration | ts-lang `regress/standard.rs` (programs in `regress/standard/`, from test262 failures): `this` is `undefined` in a plain call; `Array.prototype` / `String.prototype` methods work on what they are lent to. |
| M9-TS-3826 | Integration | ts-lang `regress/standard.rs` (programs in `regress/standard/`, from test262 failures): anything may be thrown (functions, generators, async functions, rejections; typed code too) and is caught as it is; an error's `constructor` is its class. |
| M9-TS-3827 | Integration | ts-lang `regress/standard.rs` (programs in `regress/standard/`, from test262 failures): `name` / `length` of functions as properties, class prototypes, typed array prototypes and constructors as values, `new String(x)`, `Object(x)`. |
| M9-TS-3828 | Integration | ts-lang `regress/standard.rs` (programs in `regress/standard/`, from test262 failures): `Temporal`'s constructors with their calendar. |
| M9-TS-3829 | Integration | ts-lang `regress/standard.rs`: a tuple held as `any` is an array, one with the tuple (`Array.isArray`, every method, `any[]` code, each side sees the other's writes, a changed length); `flat`, `fromEntries`, `new Set`, `structuredClone` of dynamic values. |
| M9-TS-3830 | Integration | ts-lang `regress/cases.rs`: 651 small programs print what JavaScriptCore prints (built-ins and functions as objects, plain JavaScript as written, arrays with holes and defined elements, classes and classes that extend built-ins, iterators, sloppy code, Temporal, typed programs); those that do not yet are named in `cases/known.txt`, and a named one that passes fails the test. |
| M9-TS-3532 | Integration | `{...(cond ? handlers(name) : {})}` in JSX sets the taken arm's props and handlers; the `{}` arm sets none (`tests/ui/ui.rs`, `bench/ui.ts` `condSpreadApp`). |
| M9-TS-3509 | Unit | A function nothing calls is skipped by a build; `check_unused` (`platypus-build build --check-unused`) lowers it too, so its error shows. |
| M9-SHOT-01 | Unit | `progress-shots` waits longer for effects that settle slowly: 120 frames by default, 900 for `dark-room`, 360 for `godrays-lift` (before the godrays rule), 600 for every `fog*` and other `godrays-*` example (`tests/tools/shots/src/bin/progress_shots.rs`). |
| M9-SHOT-02 | Unit | `progress-shots` shrinks a render to the given width keeping its aspect, as JPEG (quality 85) or PNG by the file name, with the `image` crate (`tests/tools/shots/src/bin/progress_shots.rs`). |
| M9-API-1100 | Unit | Asset pack hashes are fixed functions of the bytes (SipHash-1-3 128 content hash, FNV-1a path hash, CRC-32 vectors) and game paths normalize like `resolve_asset` (`crates/platypus_pack/src/hash.rs`). |
| M9-API-1101 | Unit | The LZ4 block codec round-trips (runs, text, noise, matches across the 64 KiB window), reads a reference block, and damaged input is an error, never a panic (`lz4.rs`). |
| M9-API-1102 | Unit | Pack header (64 bytes), entry (64) and chunk (24) records round-trip, the header checksum catches a flipped bit, GUIDs parse from `.meta` hex (`format.rs`). |
| M9-API-1103 | Unit | Entries round-trip by GUID and by path (source and cooked forms of one path) in memory, memory-mapped and positional-read modes; mapped uncompressed reads are views, not copies (`reader.rs`). |
| M9-API-1104 | Unit | Range reads return exactly the requested bytes across chunk edges, for compressed and stored entries. |
| M9-API-1105 | Unit | Identical bytes share chunks; building the same entries twice gives byte-identical packs; the pack id follows the content. |
| M9-API-1106 | Unit | Truncated packs, flipped TOC bytes and flipped data bytes are errors (format or checksum), never panics, over a sweep of damage. |
| M9-API-1144 | Unit | Zstd chunks round-trip whole, in ranges across chunk boundaries and under `verify`; incompressible data stays stored (`platypus_pack`). |
| M9-API-1145 | Unit | Lookup order: a key in a scene pack and in `assets.dat` comes from the scene pack, then `assets.dat`, then the folder; a patch above wins and a tombstone hides both; `pack_of`; the not-found message names `scene data, assets.dat or folder` (`platypus_pack::vfs`). |
| M9-API-1146 | Unit | A loose path that differs only in case from the file on disk reports the real spelling (`DirSource::real_case`: dev warning once, hint in the not-found message). |
| M9-API-1147 | Unit | `Vfs::open_range` reads a compressed pack entry in windows across chunk boundaries, to the end and past it. |
| M9-API-1148 | Unit | `load_sound` loads a WAV whole and streamed from a pack-only `Vfs` (offline mixer, no GPU) and a miss says `not found in assets.dat` (`platypus_app/src/main.rs`). |
| M9-API-1149 | Unit | A UI SVG image loads from the installed asset file system, not the folder (`platypus_render::ui::images`). |
| M9-API-1205 | Unit | `asset_root::mount`: loose folder, packs from `index.json` in any manifest order (scene packs above `assets.dat`), packs found by name without a manifest, a manifest path outside the folder or a missing pack is an error. |
| M9-API-1150 | Manual | `platypus-build package examples/emoji --packs --host target/debug/platypus-app.exe` (and `examples/scenes`), the exe run from its own folder with `--screenshot --frames 120`: assets load from `assets.dat` / scene packs, no `not found` in the log, the picture matches the loose build. |
| ~~M9-API-1151~~ | Unit | `Assets.exists` / `list` / `packOf` in QuickJS answer from the host's index: sorted keys, the `project.json` glob rules, `guid:` and `data:` sources, the pack of each path, nothing without an index (`platypus_engine_api/tests/batch1.rs`). (removed 2026-10-28: QuickJS removed) |
| M9-API-1107 | Unit | Stored, LZ4 and deflate packs read back the same bytes; compressed text shrinks over 4x. |
| M9-API-1108 | Unit | A pack inside a larger file (an APK asset) opens at its offset, mapped and read. |
| M9-API-1109 | Unit | The writer refuses a repeated GUID, a repeated path of the same form, and paths outside the game. |
| M9-API-1110 | Unit | The VFS answers from the last mounted source, a patch tombstone hides an asset, `guid:` and `data:` sources work, unmounting restores the old answer (`vfs.rs`). |
| M9-API-1111 | Unit | A game folder (`DirSource`, `.meta` GUIDs) and a pack answer the same calls with the same bytes, info and GUIDs; paths outside the game are refused. |
| M9-API-1112 | Unit | A path's cooked form is found beside its source form. |
| M9-API-1143 | Unit | A loaded file outside `build/assets.plan` gets a warning that names it and `include`; `.meta`, `build/` and listed files get none (`platypus_core::plan_warning`). |

## M9.b — Windows API (`docs/research/platypus-windows-plan.md`)

| ID | Kind | What it checks |
|---|---|---|
| M9-API-1400 | Unit | Window kinds parse and name round-trip; "Tool" and "" do not parse (`platypus_platform::windows`). |
| M9-API-1401 | Unit | `plan(tool, Windows)`: owner MAIN, small caption, no taskbar button, close button only. |
| M9-API-1402 | Unit | `plan(tool, MacOs)`: owner MAIN, no tool caption or taskbar rules. |
| M9-API-1403 | Unit | An embedded `child` keeps `embed_in` on Windows and X11, becomes a tool window with a warning on macOS, Wayland and others. |
| M9-API-1404 | Unit | Popups have no decorations and never take focus. |
| M9-API-1405 | Unit | `place` centres on the parent and cascades 24 px per axis, wrapping after 8. |
| M9-API-1406 | Unit | `WindowTree::close_order` lists children deepest first. |
| M9-API-1407 | Unit | A parent that would make a cycle is dropped. |
| M9-API-1440 | Unit | `WindowEvent::Moved` converts to `InputEvent::Moved` (physical outer position); `ScaleFactorChanged` maps to `ScaleChanged` (not constructible outside winit, so only `Moved` is asserted). |
| M9-API-1441 | Unit | A one-window `PlatformApp` gets the main window's events through `input` (the default `window_input`), including `CloseRequested`; other windows' are dropped (`crates/platypus_platform/tests/windows.rs`). |
| M9-API-1442 | Unit | `Open` commands over `FakePlatform` open windows and report them (`window_opened` with the physical size); a tool window's plan has the main window as owner; a key opened twice fails. |
| M9-API-1443 | Unit | A window stays hidden until the app lists it in `take_windows_to_show`. |
| M9-API-1444 | Unit | A refused close request keeps the window; closing the main window exits (children closed first) and a script `Close(MAIN)` does nothing. |
| M9-API-1445 | Unit | Closing a parent calls `window_closed` for its children first (`[3, 2]`); a `Close` for a window that went with its parent is harmless. |
| M9-API-1446 | Unit | Title, size, position, kind, flags and minimise reach the window; the plan is recomputed and the OS's `Resized` / `Moved` answers are sent. |
| M9-API-1447 | Unit | `attributes(spec, plan, ..)`: title, inner size, decorations, window level, buttons, hidden start, `active` follow the plan (`platypus_platform::windows`). |
| M9-API-1448 | Unit | Focus moves between windows with `Focused(false)` then `Focused(true)`; `events_done` runs once per step. |
| M9-API-1450 | Unit | iOS, Android and the web fail `Open` with `window_open_failed(key, "Cannot open Window due to platform restrictions (platform: android\|ios\|web)")`; the window never opens and the main window is unaffected (`FakePlatform::os`). |
| M9-API-1451 | Unit | Windows, macOS, X11, Wayland and other desktops open windows without errors (`plan(..).error` is `None`). |
| M9-API-1452 | Unit | A tool window on Wayland still opens, as a plain window, with the warning `Cannot open Window due to platform restrictions: tool windows are not supported on Wayland`. |
| M9-API-1453 | Unit | `window::open_failed` stores `openError`, runs `onOpenFailed` once with the text, leaves `isOpen` false and the main window alone; `Window.isSupported` follows `set_supported` (web-ui `web_api_window/tests/window.rs`). |
| M9-API-1454 | Unit | `onOpened` runs from `window::opened` with the client size and scale. |
| M9-API-1455 | Unit | QuickJS: `openError` is `null` until a failure then the text, `Window.isSupported`, `onOpenFailed` (`crates/platypus_native/tests/window.rs`). |
| M9-API-1456 | Integration | Compiled code: `w.openError` (`string \| null`, facade over `openErrorText`), `onOpenFailed`, `Window.isSupported`, with every GC mode (`tools/platypus_ts_tests/tests/ui/windows.rs`). |
| M9-API-1460 | Unit | Script window requests become platform commands: `Create` a tool window is an `Open` with kind Tool and parent MAIN, `Title(MAIN)` is the main title (not a command), `Close(MAIN)` is dropped (`crates/platypus_app/src/windows.rs`). |
| M9-API-1461 | Unit | A window without a position is centred on its parent (outer position and size), each further child 24 px lower and to the right; one with a position keeps it. |
| M9-API-1462 | Unit | Screenshot names are slugs of the titles (`Counter 1` is `counter-1`, `!!` is `window3`, a repeat is `counter-1-4`). |
| M9-API-1463 | Unit | The game counts as focused while any of its windows is (focus moving to a tool window never unfocuses it). |
| M9-API-1464 | Unit | Window targets (`WINDOW_TARGET \| handle`) do not collide with panel ids; physical sizes become UI pixels. |
| M9-API-1470 | Integration | A virtual window (offscreen target, `AppWindow`) draws its UI: a 40 x 40 red box reads back red at (10, 10) and not at (60, 60) (`crates/platypus_app/src/windows.rs`, shared test GPU). Acceptance run: a probe game with a tool window and `--screenshot out.png` writes `out.png` and `out-probe-tool.png` (200 x 120). |
| M9-API-1480 | Unit | `reload_begin` drops every window listener (also on the main window and on windows that stay), queued messages and pending requests, and returns the open windows without a key (never the main one) for the host to close (web-ui `web_api_window/tests/reload.rs`). |
| M9-API-1481 | Unit | `Window.create({ key })` with the key of a kept window returns that window (same handle, no `Create`), applies the new title, keeps the player's size and position, and lets the new code add listeners; a second `create` with the key is a new window. |
| M9-API-1482 | Unit | `reload_end` returns the keyed windows nobody claimed (once). Acceptance: the probe with `PLATYPUS_RELOAD_AT_FRAME=5 --frames 10` keeps the keyed tool window and replaces the keyless isolated one. |
| M9-API-1483 | Unit | The main window survives a reload with its title; the new code sets it again. |
| M9-API-1484 | Unit | A failed reload (`reload_abort`) gives the old code its window listeners back and forgets the windows the failed code made; the windows the host was to close stay open. |
| M9-API-1490 | Unit | A static property of a handle class is a getter without `this` in the manifest and the `.d.ts` (`static readonly`) (the QuickJS accessor half was removed 2026-10-28) (`crates/ts_api/tests/static_props.rs`). |
| ~~M9-API-1491~~ | Unit | A static setter writes through; assigning to a read-only static throws `TypeError` in strict mode. (removed 2026-10-28: QuickJS removed) |
| M9-API-1410 | Unit | The main window exists from the start (handle 1) and takes the title `set_main` gives (web-ui `web_api_window/tests/window.rs`). |
| M9-API-1411 | Unit | Setting a title queues `Title(w, ..)` and reads back at once. |
| M9-API-1412 | Unit | `create` returns a handle at once (2, 3, never reused), queues one `Create`, and the window is not `created` yet. |
| M9-API-1413 | Unit | `create` fills defaults per style: a tool's parent is the main window, a normal window has none, NaN size is 400 x 300, popups do not take focus, sizes clamp to 1..16384, a pending window reads a centred cascade position. |
| M9-API-1414 | Unit | Unknown styles fall back to normal; `child` cannot be set or unset after creation. |
| M9-API-1415 | Unit | Setters of one field coalesce (last value wins) while `Create` and `Close` keep their place; a second `close()` queues nothing. |
| M9-API-1416 | Unit | `opened` fills the native handle, platform, position, scale and the size the OS gave; setting a size keeps the old value until `resized`. |
| M9-API-1417 | Unit | Resize, move, focus and scale events reach their listeners once per change. |
| M9-API-1418 | Unit | An `onCloseRequested` listener can cancel the close; the cancel does not stick. |
| M9-API-1419 | Unit | `cancelClose` outside (or for another window's) close request does nothing. |
| M9-API-1420 | Unit | `closed` runs `onClosed` once and drops the listeners; a closed window takes no new ones. |
| M9-API-1421 | Unit | A closed window reads its last values and ignores setters, `focus` and `close`. |
| M9-API-1422 | Unit | `count` and `at` list open windows main first; `find(key)` and `byHandle`; a taken key still creates the window. |
| M9-API-1423 | Unit | `parent`, `isChild`, `childCount`, `childAt`; a closed parent is ignored. |
| M9-API-1424 | Unit | `Window.current` is the window whose event is being dispatched, else the main window; guards nest. |
| M9-API-1425 | Unit | `off` removes any listener by token, once. |
| M9-API-1426 | Unit | `Window.main.close()` asks to quit (`Application.quit`) and queues no `Close` (`crates/platypus_engine_api/tests/window_quit.rs`; web-ui `web_api_window/tests/window.rs` checks its `take_quit` flag). |
| ~~M9-API-1430~~ | Unit | A QuickJS call with one options object fills the `#[options]` function's optional parameters by camelCase name (`crates/ts_api/tests/options.rs`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-1431~~ | Unit | Left-out, `undefined` and `null` keys take the declared defaults (NaN, empty, false, the `= value`). (removed 2026-10-28: QuickJS removed) |
| ~~M9-API-1432~~ | Unit | Positional calls still work; plain objects are options objects, arrays, functions, dates, class and value-class instances are not. (removed 2026-10-28: QuickJS removed) |
| M9-API-1433 | Unit | `Window.create({ title, style: "tool", width })` in QuickJS: `Window.main` and `Window.count` are properties, `isChild`, `parent.handle`, flags through the object (`crates/platypus_native/tests/window.rs`). |
| M9-API-1434 | Unit | Window listeners run from QuickJS; `w.onCloseRequested(() => w.cancelClose())` makes `close_requested(w)` false; a closed handle keeps its last values. |
| M9-TS-2800 | Integration | Compiled `Window.create({ title, style: "tool", width, height, key })` maps the keys by name; the tool's parent is the main window (`tools/platypus_ts_tests/tests/ui/windows.rs`, `bench/windows.ts`). |
| M9-TS-2801 | Integration | `Window.main` reads as a property in compiled code and its title goes to the host as `WindowRequest::Title(MAIN, ..)`. |
| M9-TS-2802 | Integration | The static `Window.focused` (undefined when none) and the instance `w.focused` both resolve; `focus_changed` flips both. |
| M9-TS-2803 | Integration | Window listeners from compiled closures run (resize, closed) and `cancelClose` from `onCloseRequested` cancels. |
| M9-TS-2804 | Integration | `Window.count` and `Window.at(i)` list the windows in order and drop a closed one. |
| M9-TS-2805 | Integration | `createRoot(win).render(..)` queues a window mount (`web_ui_bridge::take_window_mounts()`), not a screen mount; `createRoot(Window.main)` is the screen (target 0). |
| M9-TS-2806 | Unit | `platypus-build types` declares `Window` (static readonly `main`, `current`, `count`), `WindowOptions`, `WindowStyle`, and `createRoot(target?: WorldPanel \| Window \| number)` (`tools/platypus_build`). |
| M9-TS-2807 | Unit | `tsc` accepts a program that opens windows, listens, mounts roots, and rejects an unknown style. |
| M9-TS-2820 | Unit | `createRoot(win)` of a window object commits to the target `0x4000_0000 \| handle` (`js/react/test/window_root.test.tsx`); a second root for it names the window in the error. |
| M9-TS-2821 | Unit | `createRoot` of the main window (handle 1) is the screen root (no target); panels still take `{ id }` or a number. |
| M9-TS-2822 | Unit | `@platypus/engine` exports the global `Window` (`js/engine/test/window.test.ts`, with `globalThis.Window` stubbed). Acceptance: a bun-built game with a tool window and an isolated one, run with `--screenshot`, writes both window PNGs and logs `run in domain 3`, `timer in domain 3` and `onOpened`. |
| M9-TS-2831 | Integration | A compiled timer fires in the domain that set it (`ts_rt_timers_advance_domain`): another domain's advance leaves it alone, and `Window.current.domain` inside it is its own; a promise job runs with the domain that queued it (`ts_rt_set_domain_hooks`). |
| M9-TS-2832 | Integration | A paused domain's timers wait (nothing is advanced), then the first advance fires an interval once, not once per missed period. |
| M9-TS-2833 | Integration | QuickJS timers keep their domain: `tick_domain(now, d)` fires only that domain's timers with `__platypus_enter_domain(d)` around each (`crates/platypus_script/tests/domains.rs`). |
| M9-TS-2834 | Unit | Focus moving to a tool window (or its child) keeps the main domain focused: `domain_focused` over a `WindowTree` and a focused set (`crates/platypus_app/src/windows.rs`). |
| M9-TS-2835 | Unit | Focusing an isolated window unfocuses the main domain, which then pauses without `runInBackground` (and not with it); an isolated domain pauses by its own lifecycle. |
| M9-TS-2836 | Unit | The app pauses only when every domain is paused; with the main game paused and another domain live, frames are capped at 30 Hz (`lifecycle::app_paused`, `frame_cap_with`). Acceptance: the screenshot probe with an isolated window writes three PNGs and the isolated `run` / timer log domain 3. |
| M9-TS-2837 | Unit | Events of an isolated window queue for its domain in arrival order (window state events apply at once); a closed root's queue goes with its domain. |
| M9-API-1492 | Unit | Domain focus is per domain: `Window.domainFocused` follows the current domain, `onDomainFocusChanged` runs only for its own domain with that domain current, `Window.off` removes it (web-ui `web_api_window/tests/families.rs`). |
| M9-API-1493 | Unit | `runInBackground` is kept on a root (`window::run_in_background`), and `Window.current` is the current domain's root unless a window event is entered. |
| M9-API-1495 | Unit | A window without a parent (normal / borderless) is the root of an isolated family with its own domain (`isIsolated`, `root`, `domain`); tools, dialogs and popups default to the creating domain's root; a normal window with a parent joins its family; a parent from another family is ignored. |
| M9-API-1496 | Unit | Another family's windows can be read but not changed (warning, nothing queued) except `run` / `on*` by the creator during setup (until `end_frame`); `run` and listener callbacks run with the root's domain current. |
| M9-API-1497 | Unit | `input` is per event domain: keys, mouse and gamepads of an isolated domain do not reach the main game, `tick_domain` / `blur_domain` act on one domain, and reads follow `window::current_domain()` (`crates/platypus_engine_api/tests/input_domains.rs`). |
| M9-API-1498 | Unit | Messages queue per domain and arrive at the next `deliver`, in posting order with the sender as `from`, the target's listeners before the domain's; ones posted during delivery wait; over 1 MiB is refused; a closed target refuses and drops queued messages (web-ui `web_api_window/tests/messages.rs`). |
| M9-API-1499 | Unit | A request gets one reply (a second `replyJson` is false), or fails with `no request listener`, `timed out` (once) or `window closed`; a late reply from a domain listener works; `broadcast` reaches the root of every other family and never the sender's own. |
| ~~M9-API-1500~~ | Integration | QuickJS `input` follows the current event domain: main reads its own keys, an isolated window's `run` callback reads its own (keys, mouse, per-domain frame `tick`), a promise job reads the main domain's, `blur` clears only that domain's keys, and listeners belong to the registering domain (`game_input.rs`, `tests/fixtures/src/input_domains.ts`). (removed 2026-10-28: QuickJS removed) |
| M9-API-1501 | Integration | `render_sync` turns native fog (mode, range, colour, height fog, light shafts), auto / fixed exposure and its blend time, a pyramid spot light with its volumetric intensity, a fog volume and `Camera.fog = false` into the renderer's views, and the player's quality switch for auto exposure takes the auto part out again (no GPU; `render_sync.rs`). |
| M9-API-1502 | Unit | `RenderSettings` fog starts off; an unknown mode is ignored; setting a height fog or light shaft property turns it on with the defaults, and its `...Enabled` switch turns it off (`crates/platypus_render_api/tests/fog_settings.rs`). |
| M9-API-1503 | Unit | Auto exposure properties and curve points; `freezeExposure()` sets the manual exposure to the main camera's read-back exposure and turns auto exposure off (nothing to freeze to before the first read-back). |
| M9-API-1504 | Unit | A physical camera's `physicalExposure` is log2(N^2 / t) - log2(ISO / 100); `Camera.fog`, `exposure`, `sceneBrightness` and `resetExposure()` counts. |
| M9-API-1505 | Unit | `RenderStats` is what the host reported; `GraphicsSettings.lightUnits` follows `set_physical_light_units`. |
| M9-API-1506 | Unit | `Light.volumetricIntensity` / `spotShape` / `aspectRatio` (unknown shape ignored), `Light.count()` / `at(i)`, `FogVolume` properties, and both save with scene files. |
| M9-API-1507 | Unit | `LineRenderer2D` starts unfilled (`fillRule` `evenodd`, `sortingOrder` 0); writing `fillColor` turns the fill on, `fillColor = null` takes it away; an unknown fill rule is ignored (`crates/platypus_render_api/tests/line_text.rs`). |
| M9-API-1508 | Unit | A fill saves as `fillColor` (a colour, or `null` for none) next to `fillRule` and `sortingOrder`; loading restores them, `null` clears. |
| M9-API-1509 | Unit | `TextMesh` defaults (32 px, white, centred, 100 pixels per unit, resolution 2), `attach` / `findOn`, an unknown alignment ignored, and it goes with its object. |
| M9-API-1510 | Unit | A `TextMesh` saves and loads with scene files; an unknown property and a wrongly shaped one are each warned about. |
| M9-API-1700 | Integration | The incremental render sync matches a full rebuild: a compiled game makes random changes for 150 frames (renderers made, destroyed, disabled, given other materials; materials recoloured; lights made, destroyed and dimmed; the camera's field of view; 2D shapes' points and fills; planes' sizes; particle rates; line renderer tubes made, bent and destroyed) and after every frame the views' components equal those a fresh sync builds from the registries (`render_sync.rs`). |
| M9-API-1701 | Integration | A frame in which no registry changed walks no renderer (the versions and the pass stay) and still matches a full rebuild (`render_sync.rs`). |
| M9-API-1511 | Integration | A compiled game's filled `LineRenderer2D` (rule, order, `Shapes.rectangle`), an unfilled one, a `TextMesh` and a `SplineAnimate` rider reach the renderer: the text spec in the panels' id space, strokes and fill triangles in the view (no GPU; `render_sync.rs`). |
| M9-TS-2838 | Integration | `win.postMessage(obj)` in compiled code queues the JSON of the argument's static type (`{"kind":"select","p":[1,2,3],"ids":[1,2],"name":"Player"}`, a `Vector3` as an array), to the isolated window's domain (`tools/platypus_ts_tests/tests/ui/windows.rs`). |
| M9-TS-2839 | Integration | `onMessage<T>(f)` (and `onMessage((from, msg: T) => ..)`) parses the message into the declared type; a message with the wrong shape throws inside the listener and is logged through `callback::take_errors`. |
| M9-TS-2840 | Unit | A handle (or a function, Map or Set) anywhere in a message, request or reply type is a compile error naming the path (`message.go`, `message.list[].target`, `reply.who`); `request` without a reply type, and `onMessage` without a type, are compile errors. |
| M9-TS-2841 | Integration | `await win.request<{ n: number }>(..)` resolves with the typed reply once both domains were delivered and the microtasks ran. |
| M9-TS-2842 | Integration | `request` rejects with `timed out`, `window closed` and `no request listener`. |
| M9-TS-2843 | Integration | `Window.broadcast(data)` reaches the other family's `Window.onMessage<T>` listener; the sender's own domain gets nothing. |
| ~~M9-TS-2844~~ | Integration | In QuickJS `win.postMessage(obj)` / `win.onMessage(f)` / `Window.onMessage(f)` / `win.run(f)` round-trip through `deliver` in two domains; a value class travels as `[x, y, z]`; `Window.broadcast` reaches the other family (`crates/platypus_native/tests/window.rs`, `QUICKJS_PRELUDE`). (removed 2026-10-28: QuickJS removed) |
| M9-TS-2845 | Integration | `postMessage` in QuickJS throws `TypeError` (naming the key) for engine handles, functions, `undefined` and cycles and queues nothing; over 1 MiB returns false. |
| M9-TS-2846 | Integration | In QuickJS `win.request(data)` returns a promise that resolves with the parsed reply after both domains delivered and the job queue ran; it rejects with `timed out`, `no request listener`, and `request refused` for a closed window. |
| M9-TS-2847 | Integration | A function returning a number, string, class object, object literal or element is a valid `onClick` (top-level function or arrow); clicking runs it and drops the result, also with a collection at every allocation (`tests/ui/ui.rs`). |
| M9-TS-2848 | Integration | The same functions, passed as a `() => void` callback argument, run and their results are dropped (`tests/ui/ui.rs`). |
| M9-TS-2849 | Integration | Top-level `if`/`else`, `for`, `while`, `do-while`, `switch`, `try/catch/finally`, labelled loops and bare blocks (with block-scoped `let`/`const`) run in source order with the surrounding top-level `const`/`let` and calls, and match bun (`bench/toplevel.ts`: `topLog`, `topNumbers`, `topSquares`; `tests/lang/toplevel.rs`). |
| M9-TS-2850 | Integration | A top-level `if` calls a function declared later in the file (hoisted) and the result matches bun (`topLog`, `later`). |
| M9-TS-2851 | Integration | Control-flow statements at the top of an imported module run when the module is bundled and match bun (`bench/toplevel_dep.ts`, `topImported`). |
| M9-TS-2852 | Integration | A `for` loop at the top level fills an array that functions use later (`topSquares`), also with a collection at every allocation. |
| M9-TS-2853 | Integration | A top-level `return` and a statement kind the compiler cannot lower (a namespace) are compile errors naming the statement and its line; nothing is dropped silently. |
| M9-TS-2854 | Integration | `win.request<R>` and `onRequest<T, R>` in compiled code decode a program-declared interface, a type alias, an array of aliases, `number[]` and a nested anonymous type (with an array and a nullable field), also with a collection at every allocation (`bench/windows.ts`, `tests/ui/windows.rs`). |
| M9-TS-2855 | Integration | In compiled code `win.emit(name, payload?)` reaches `win.on(name, (payload: T, from) => ..)` decoded as the handler's declared type (an interface, an array, no payload); other names and raw messages are ignored without errors (a raw `onMessage` never sees an event); the payload text reaches `onEventJson` (the wire form is `{"$e":name,"d":payload}`); `win.off(token)` removes the listener; also with a collection at every allocation (`bench/windows.ts`). |
| M9-TS-2856 | Integration | `await win.ask<R>(name, payload?)` resolves with the return value of `win.answer(name, f)` for a declared interface, an anonymous object type, a number from an array payload and a string from a handler without parameters. |
| M9-TS-2857 | Integration | In compiled code `ask` of a name no `answer` handles rejects at once with `no answer for "<name>"` (before the timeout), also for a window with no listener or only a raw `onRequest`. |
| M9-TS-2858 | Integration | An empty event name throws `Window event names must not be empty`; an event over 1 MiB as JSON is refused (`emit` returns false, `ask` rejects with `request refused`). |
| M9-TS-2859 | Integration | `Window.emitAll(name, payload?)` reaches the other family's raw listener as the named-event envelope. |
| M9-TS-2860 | Unit | A handle in an `emit` payload, `ask` without a reply type and an `on` handler whose payload type cannot be inferred are compile errors. |
| M9-TS-2861 | Integration | In QuickJS `win.emit(name, payload?)` reaches `win.on(name, (payload, from) => ..)` (also from an isolated domain to the main window); other names and raw messages are ignored; raw listeners do not see events; `off(token)` removes the listener; `Window.emitAll` reaches the other family (`crates/platypus_native/tests/window.rs`). |
| M9-TS-2862 | Integration | In QuickJS `win.ask(name, payload?, timeoutMs?)` resolves with what `win.answer(name, f)` returned (`null` for no return value), rejects at once with `no answer for "<name>"` for an unanswered name, also for a window without request listeners. |
| M9-TS-2863 | Integration | In QuickJS an empty event name throws `TypeError: Window event names must not be empty` from `emit`, `on`, `answer`, `ask` and `Window.emitAll`; handles in a payload throw; over 1 MiB makes `emit` return false and `ask` reject with `request refused`. |
| M9-TS-2864 | Integration | In compiled code raw `onMessage` / `onRequest` listeners never see named-event envelopes (`emit`, `emitAll`, `ask`); `on` ignores raw messages. |
| M9-TS-2865 | Integration | In QuickJS events and raw messages are separate layers: raw `onMessage` / `onRequest` miss `emit` / `ask`, `on` / `answer` miss `postMessage` / `request`; a hand-posted `{"$e":..}` object counts as an event. |
| M9-TS-2866 | Integration | `on_event_json(name)` / `on_answer_json(name)` get only their name's envelopes (payload text, `""` without one); an unanswered named request fails at once with `no answer for "<name>"`; `off` removes an answer; malformed envelopes are raw messages. |
| M9-TS-2867 | Unit | `window::parse_event` reads `{"$e":name}` / `{"$e":name,"d":payload}` (escaped names, nested payloads) and nothing else. |
| M9-TS-2870 | Unit | A bare import is a file, a folder index or a subpath of `src/modules/` (`.ts` / `.tsx`), loaded before the importer. |
| M9-TS-2871 | Unit | A bare import that is not found says where it looked (`src/modules/foo.ts`, ...) and to copy a package's `.ts` source in. |
| M9-TS-2872 | Unit | `@platypus/*` and `react` stay erased and win over a module of the same name. |
| M9-TS-2873 | Unit | Modules import each other relatively and by name; a module imported twice is in the bundle once. |
| M9-TS-2874 | Integration | A program importing a `src/modules` file by bare name compiles and runs. |
| M9-TS-2875 | Unit | The `tsc` config maps bare imports to the entry's `modules/` folder (`paths`). |
| M9-TS-2876 | Integration | A top-level function nothing refers to is not compiled (an unsupported construct in it does not fail the build); one called directly, through another function or as a value still fails with its line. |
| M9-TS-2877 | Unit | A dependency that declares an engine global (`class Random`) is renamed (`Random_2`) in its own file and what imports it; the engine's `Random` stays. |
| M9-TS-2878 | Unit | `global_names` reads the declared names of `types/platypus.d.ts` (classes, namespaces, functions, constants, enums, interfaces, aliases). |
| M9-TS-2879 | Integration | A build of a game whose `src/modules` file declares `class Random` keeps the engine's `Random.value` and renames the module's class. |
| M9-TS-2880 | Integration | `RenderSettings.heightFog` / `volumetricFog` / `autoExposure` / `fixedExposure` assignments of objects (also `cond ? {..} : null`) are facade writes over the field setters; `fixedExposure` reads back as a number or null (`bench/facade.ts`). |
| M9-TS-2881 | Integration | `Mesh.createFlat(..)` / `mesh.setFlat(..)` take typed arrays or `number[]` (copied at the engine boundary), and `Random.pick(list)` is a random item or undefined. |
| M9-TS-2882 | Integration | `Light.illuminanceAt` sums each light's lux on a point (directional head-on, point and spot in lumens over 4 pi); `Light.count()`. |
| M9-TS-2883 | Integration | An optional `rotation?: Quaternion` passed into `new GameObject(name, { position, rotation })` is left alone when missing, and `props.on === false` on an optional boolean is false for a missing one. |
| M9-TS-2884 | Integration | `RenderSettings.bloom = b` with `b: BloomSettings | null` (not a literal) goes through the facade write; the examples of the fog and god rays family build and render (checked by eye, `tests/output`). |
| M9-TS-2885 | Integration | `Shapes` makes GDI-style outlines (rectangle, rounded rectangle, ellipse, arc, pie, polygon, open and closed curves) with the right point counts and positions (`bench/facade.ts`). |
| M9-TS-2886 | Integration | `Spline` (a TypeScript class in the facade): length, `evaluate` by distance, `nearest`, closed splines, `insertKnot` / `removeKnot` / `setPosition` / `setMode`, `tangent`, `sample`, `version`. |
| M9-TS-2887 | Integration | `SplineAnimate` places its object by distance along the spline (through a compiled game in `render_sync.rs`; see M9-API-1511). |
| M9-TS-2888 | Integration | `LineRenderer2D.fillColor` reads and writes a colour or `null` (also in an `addComponent` options object) and `sortingOrder`; `TextMesh` takes its options. |
| M9-TS-2889 | Integration | `Camera.screenToWorldPoint` for an orthographic camera (middle and corner) and a perspective one (60 degrees, 10 in front). |
| M9-TS-2890 | Integration | Interface method signatures (also optional ones), named tuple elements and a method shorthand in an object literal compile and run (`tests/lang/jit.rs`). |
| M9-TS-2891 | Integration | A closure inside a closure in a top-level initialiser shares the outer closure's locals. |
| M9-TS-2892 | Unit | An error after a multi-line JSX element is reported at its own line. |
| M9-TS-2893 | Unit | A comment naming a facade trigger does not pull in a chunk written over a class the program's engine API lacks. |
| M9-API-1512 | Integration | `await SceneManager.loadSceneAsync(path, mode)` in a compiled game resolves with the `Scene` (its `path` is set) in the tick that read the file; code after the await runs in that tick (`native.rs`). |
| M9-API-1513 | Integration | `loadSceneAsync` rejects with an `Error` for a missing file, a file that is not a scene and a path outside the game folder; an `async onStart()` can await it (`native.rs`). |
| M9-API-1514 | Integration | A component awaiting a delay in an object that is destroyed meanwhile continues after the await; writing to the dead object does nothing (GC stress, `native.rs`). |
| M9-API-1515 | Integration | An `async () => {..}` JSX handler (`onClick`) awaits a microtask and a `Task.delay` and the state it sets re-renders (`native.rs`). |
| M9-API-1516 | Integration | A hot reload drops the old code's timers and awaits (`ts_rt_events_clear`): only the new code's own wait fires (`native.rs`). |
| M9-API-1517 | Integration | `Prefab.load(path)` resolves with the prefab (instantiable) and rejects for a missing file (`native.rs`). |
| M9-API-1518 | Integration | Components that a UI event's handler re-renders, and their effects, run with the scene current (`Native::settle`; also the world panels' and windows' settle): a `useState` initializer's `new GameObject` is made and `GameObject.roots` is seen (`native.rs`). |
| M9-TS-2894 | Integration | A compiled `answer` handler may be `async` (`Promise<R>`): the reply goes out when the promise resolves, a rejection fails the asker's `ask` with the error's message (`tests/windows.rs`). |
| M9-TS-2895 | Integration | A compiled raw `onRequest` handler may be `async`: it replies later, and a rejection before the reply fails the `request`. |
| M9-TS-2896 | Integration | In QuickJS async `answer` and `onRequest` handlers reply when resolved and reject to the asker (`Window.replyError`). |
| M9-TS-2897 | Integration | `async function load<T>(x: T): Promise<T>` and `load<number>(3)` / `load(true)` (bun-compared, `bench/promises2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-2898 | Integration | `async function wrap<T>(f: () => T): Promise<T>`: `T` inferred from a closure's result (bun-compared). |
| M9-TS-2899 | Integration | `Promise<T[]>` from a generic function (bun-compared). |
| M9-TS-2900 | Integration | `Promise<Map<string, T>>` from a generic function when `Promise<Map<string, number>>` is written once (bun-compared). |
| M9-TS-2901 | Integration | `function delay<T>(ms, v: T): Promise<T>` with `new Promise<T>(..)` and `setTimeout` (bun-compared). |
| M9-TS-2902 | Integration | Generic `retry<T>(f: () => Promise<T>)`: `T` inferred from a promise-returning closure; `try`/`catch` around `await` in a loop (bun-compared). |
| M9-TS-2903 | Integration | `function twice<T>(p: Promise<T>): Promise<T[]>` with `.then` on a generic promise (bun-compared). |
| M9-TS-2904 | Integration | Generic `each<T, U>(xs, f): Promise<U[]>` over `Promise.all(xs.map(f))` (bun-compared). |
| M9-TS-2905 | Integration | `class Box<T>` holding a `Promise<T>` and an async method returning `Promise<T>` (bun-compared). |
| M9-TS-2906 | Integration | A generic function promising a program class (inferred and written `<Foo>`): the promise class exists for every declared class once a generic promise is written (bun-compared). |
| M9-TS-2907 | Integration | A recursive generic async function (bun-compared). |
| M9-TS-2908 | Integration | Async methods keep `this` across awaits (bun-compared). |
| M9-TS-2909 | Integration | Promises of interfaces (object literal result) and of `T \| null` (bun-compared). |
| M9-TS-2910 | Integration | `await` in `try`, `catch` and `finally` blocks (bun-compared). |
| M9-TS-2911 | Integration | `for await (const x of ..)` over an array of promises and over plain values, with `continue` / `break` (bun-compared). |
| M9-TS-2912 | Integration | `Promise.withResolvers<T>()` (value, `void`, rejection; bun-compared). |
| M9-TS-2913 | Integration | `await` of a plain value, of an async IIFE, of `Promise.resolve()` and `Promise.resolve("literal")` (bun-compared). |
| M9-TS-2914 | Integration | Timers, `Promise.all` and `Promise.race` inside async code (bun-compared). |
| M9-TS-2915 | Integration | `catch`, `finally` and `allSettled` over rejections (bun-compared). |
| M9-TS-2916 | Integration | An unhandled rejection is reported once, after the microtask queue drained, as a level-4 console line with the error's `name: message`, and the program goes on. |
| M9-TS-2917 | Integration | A rejection handled in the same drain is not reported; a `then` chain reports only its last promise. |
| M9-TS-2918 | Integration | An exception escaping a `setTimeout` or `queueMicrotask` callback is reported and the other timers still run. |
| M9-TS-2919 | Integration | Clear compile errors: `Promise.all` of promises of different types, top-level `await`, `Promise<Promise<T>>`, async generators; a generic promise of a type no `Promise<..>` names (alias) compiles and runs since ts-lang merge-all. |
| M9-TS-2600 | Unit | There is one host, `platypus-app` (`package::HOST`); a missing explicit `--host` is an error. |
| M9-TS-3000 | Integration | `let mode: M = "a"; if (o.mode !== undefined) mode = o.mode;` (a union local assigned from an optional field; formerly a Cranelift panic) equals bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3001 | Integration | The same with `as M`, a `const` copy and `o.mode as M` equals bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3002 | Integration | `??` over optional and nullable union members equals bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3003 | Integration | Union members as arguments, optional parameters, return values and `Dir | undefined` results equal bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3004 | Integration | Union members in class fields, arrays, `Map` keys and values (`Map.get` over members), object literals equal bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3005 | Integration | `switch`, `===` and `!==` over a union and over `union | undefined` equal bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3006 | Integration | Comparing members, `indexOf` / `lastIndexOf` / `includes` over union arrays equal bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3007 | Integration | A member read as a `string` (`toUpperCase`, `length`, `+`, templates, `join`) equals bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3008 | Integration | `keyof typeof TABLE` is the union of the object's keys; `TABLE[k]` equals bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3009 | Integration | A loop carrying a union local assigned from optional fields equals bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3010 | Integration | `JSON.stringify` / `JSON.parse` of an optional member field and 200 objects under GC churn equal bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3011 | Integration | `switch` over an optional member field of a class, with `case undefined` equals bun's (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3012 | Integration | A string literal outside the declared union (`const m: M = "c"`) is a compile error naming the literal and the members, with a line number (`platypus_ts_tests/tests/lang/unions.rs`, `bench/unions_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3013 | Integration | A conditional of two object shapes is their union; a mismatch against it names both shapes by their fields (`number where { bottom: f64 } \| { top: f64 } is expected`), not by internal ids such as `Union#2` (`platypus_ts_tests/tests/lang/unions.rs`). |
| M9-TS-3020 | Integration | `Array.from({ length: n }, f)` over numbers, strings, objects and booleans equals bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3021 | Integration | `Array.from(array | Set | map.keys() | map.values(), f)` equals bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3022 | Integration | `new Array<T>(n)`, `new Array(n).fill(x)` (element type from `x`), `.fill(..).map(..)` equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3023 | Integration | `fill(x, start, end)` with negative and out-of-range bounds, and the returned array, equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3024 | Integration | `flat()`, `flat(2)`, `flatMap` over numbers, strings and objects equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3025 | Integration | `indexOf` / `lastIndexOf` / `includes` (with `fromIndex`) over numbers, strings, union members, booleans and objects equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3026 | Integration | `Math.min(5, ...xs)`, `Math.max(...xs)`, `f(a, ...xs)` into rest parameters equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3027 | Integration | `add3(...tuple)` and `greet(...pair)` into fixed parameters equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3028 | Integration | Array and object spread `[...a, ...b]`, `{ ...o, y: 5 }` still equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3029 | Integration | `arr[arr.length] = x` grows the array (numbers, strings, objects, union members; 40 appends) equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3030 | Integration | An out-of-bounds read is `undefined` (also negative and with `??`), never garbage, equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3031 | Integration | Spread edge cases: defaults and rest after a spread, method calls, typed arrays, `flat(Infinity)`, `flat(0)` equal bun's (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3032 | Integration | A write past the length grows the array (the slots between are holes, joined as ""); a negative or fractional index throws a `RangeError` and leaves the array as it was (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3033 | Integration | The `RangeError` message of a negative index names the index (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3034 | Integration | Out-of-range writes to a typed array are still ignored (`platypus_ts_tests/tests/lang/arrays2.rs`, `bench/arrays2_cases.ts`, normal, GC stress, GC off). |
| M9-TS-3100 | Integration | No hand-written declaration file under `tools/` (no `.d.ts`, no `include_str!` of one; strict since `engine_ts.d.ts` went), the TypeScript compiled into games is the listed set (`ui.ts`, `temporal.ts`) and no Python step is under `tools/web_ui_ts` (`tools/platypus_build/tests/generated_dts.rs`). |
| M9-TS-3101 | Integration | The compiler built-ins declare no top-level name a manifest declares, and every class or namespace a built-in member, static or constructor belongs to exists in the manifests (`tools/platypus_build/tests/generated_dts.rs`). |
| M9-TS-3102 | Integration | The generated `types/platypus.d.ts`, parsed with oxc and normalised (one line per declaration and member, sorted), equals the blessed snapshot `tools/platypus_build/tests/golden/api_surface.txt`; `PLATYPUS_BLESS=1` rewrites it (`tools/platypus_build/tests/generated_dts.rs`). |
| M9-API-1600 | Integration | `Shapes` from QuickJS return `Vector2` instances with the old defaults (64 points, rounded corners, rectangle corners) (`crates/platypus_native/tests/outlines.rs`). |
| M9-API-1601 | Integration | `Shapes.arc`, `pie`, `regularPolygon`, `triangle`, `bezier`, `curve`, `closedCurve` from QuickJS (the cases of the old JS test `M5-RND-25`) (`crates/platypus_native/tests/outlines.rs`). |
| M9-API-1602 | Integration | `Shapes.polygon(...points)` takes arguments, a spread and none; a bad argument is a `TypeError` (`crates/platypus_native/tests/outlines.rs`). |
| M9-API-1610 | Integration | The manifest lists enums, records, list results, a rest parameter, `options_after`, `like` and the doc comments, in `Namespace` and in the JSON (`crates/ts_api/tests/records_enums.rs`). |
| M9-API-1611 | Integration | The enum helpers (`name`, `parse`, `index`, `from_index`, the names list) convert both ways (`crates/ts_api/tests/records_enums.rs`). |
| M9-API-1612 | Integration | List and record results come back flat through `ts_api_result`; enums travel as indexes (unknown ones are the first value); `platypus_<Enum>_name` gives a name (`crates/ts_api/tests/records_enums.rs`). |
| ~~M9-API-1613~~ | Integration | QuickJS gets arrays, objects, strings, rest arguments and an options object after a parameter (`crates/ts_api/tests/records_enums.rs`). (removed 2026-10-28: QuickJS removed) |
| M9-API-1614 | Integration | A create with `options(after = ..)` reads the parameters after the named one through the shim (`crates/ts_api/tests/records_enums.rs`). |
| M9-API-1615 | Integration | A program with a pending top-level `await` shows the UI it mounted before it, keeps the registered class unspawned for frames, and spawns it (and runs its first update) once the timer lets the module finish (`crates/platypus_app/src/native.rs`). |
| M9-API-1616 | Integration | A rejected top-level `await` stops the startup: `startup_error()` names the module and the error and nothing spawns (`native.rs`). |
| M9-API-1617 | Integration | A scene that names a component class no `register` call named gets a warning naming the class and saying it never registered (`native.rs`). |
| M9-API-1618 | Integration | A hot reload into a program that awaits restores the saved world and spawns the new class once its startup has finished (`native.rs`). |
| M9-API-1619 | Unit | `@platypus/engine`'s `Assets.exists` / `list` / `packOf` hand over to the engine's `Assets` namespace (QuickJS parity) and answer as an empty game without it (`js/engine/test/assets.test.ts`). |
| M9-API-1620 | Integration | A `Vec<String>` result of `#[ts_api]`: the shim returns the count, `ts_api_result_str(i)` gives the strings (empty past the end), the manifest says `list:string` (`crates/ts_api/tests/records_enums.rs`). |
| M9-TS-3103 | Unit | Enums, records, lists, rest, docs, `like` and `options_after` become declarations (`tools/web_ui_ts/src/types_dts.rs`). |
| M9-TS-3110 | Integration | Every point of every `Shapes` function on edge cases equals the old compiled TypeScript (`RefShapes`) bit for bit, in normal, stress GC and collection-off modes (`tools/platypus_ts_tests/tests/engine_api/outlines.rs`, `bench/outlines.ts`). |
| M9-TS-3111 | Integration | Shape points are `Vector2` objects; object literals pass where points go (`tools/platypus_ts_tests/tests/engine_api/outlines.rs`). |
| M9-API-1603 | Integration | `Spline` from QuickJS: through its knots, the same points as `Shapes.curve`, linear and bezier knots, evaluate by distance, closing, `sample` counts, `instanceof` and `[object Spline]` (`crates/platypus_native/tests/splines.rs`; the cases of the old JS test `M5-SPL-01`). |
| M9-API-1604 | Integration | `Spline.nearest`, `insertKnot` / `setPosition` / `setMode` / `setTangents` / `removeKnot`, version, and `knots` as a snapshot of copies (`crates/platypus_native/tests/splines.rs`). |
| M9-API-1605 | Integration | `TangentMode` strings, `name` / `parse`, and a `TypeError` for an unknown name (`crates/platypus_native/tests/splines.rs`). |
| M9-TS-3112 | Integration | Native splines equal the old compiled TypeScript (`RefSpline`) on every number, for 0 to 6 knots, open / closed, three tensions, and after every mutator, in every GC mode (`tools/platypus_ts_tests/tests/engine_api/outlines.rs`). |
| M9-TS-3114 | Integration | `Spline.knots`, `locate` and `nearest` give plain objects, `TangentMode` is a string with `name` / `parse` (`tools/platypus_ts_tests/tests/engine_api/outlines.rs`). |
| M9-TS-3113 | Integration | `SplineAnimate.pose(..)` equals the old component's `t` and direction for every loop mode, duration (0 and negative included) and elapsed time (`tools/platypus_ts_tests/tests/engine_api/outlines.rs`). |
| M9-TS-3115 | Integration | A `SplineAnimate` added with options and found again; the host `spline::update` moves its object along a ping-pong path (`tools/platypus_ts_tests/tests/engine_api/outlines.rs`). |
| M9-TS-3116 | Integration | A `SplineAnimate` places its object on the path facing along it, in every loop mode and in a container's space (the old `js/engine` `SplineAnimate` test) (`tools/platypus_ts_tests/tests/engine_api/outlines.rs`). |
| M9-API-1606 | Integration | `SplineAnimate.pose`, `progress` and `facing` from QuickJS (`crates/platypus_native/tests/splines.rs`). |
| M9-API-1607 | Integration | A `SplineAnimate` and its spline survive a scene file: the inline `Spline` asset, loop mode and alignment names, the container reference (`crates/platypus_native/tests/splines.rs`). |
| M9-TS-3120 | Integration | `function f(o: Partial<Opts> = {})` with the parameter left out, partly and fully given equals bun's (`tools/platypus_ts_tests/tests/lang/utility.rs`, `bench/utility_cases.ts`). |
| M9-TS-3121 | Integration | A full value (and `{}`) where a `Partial<T>` goes; absent fields read as `undefined` (`utility.rs`). |
| M9-TS-3122 | Integration | `Pick<T, K>` / `Omit<T, K>` over an interface with function and data fields; a full value goes where the picked type is expected (`utility.rs`). |
| M9-TS-3123 | Integration | `Required<T>` and `Readonly<T>` (`utility.rs`). |
| M9-TS-3124 | Integration | `Partial<Class>` for a class declared after its use; methods of the class still work (`utility.rs`). |
| M9-TS-3125 | Integration | `{ ...base, ...look }` with a `Partial` spread: a field that is absent leaves the earlier value (`utility.rs`). |
| M9-TS-3126 | Integration | `Partial<Record<Union, V>>` tables and arrays of `Partial` objects (`utility.rs`). |
| M9-TS-3127 | Integration | `Partial<LineRenderer2D>` / `Partial<TextMesh>` option bags spread into `addComponent` options, or passed as a variable (`tools/platypus_ts_tests/tests/engine_api/facade.rs`). |
| M9-TS-3128 | Integration | `const f = Util.twice`, `Util.label`, `Math.abs`, `Math.max`, `Math.pow` as values; static methods and `Math.sqrt` passed as arguments equal bun's (`tools/platypus_ts_tests/tests/lang/misc.rs`, `bench/misc_cases.ts`). |
| M9-TS-3129 | Integration | `xs.map(Math.abs)`, `map(Math.floor)`, `map(Math.round)`, `filter(Math.abs)` equal bun's (`misc.rs`). |
| M9-TS-3130 | Integration | `null as T \| null`, `[] as T[]`, `{} as T` in object literals, consts and locals (`misc.rs`). |
| M9-TS-3131 | Integration | Class fields with no annotation initialised by `new Float32Array(n)`, `new Map<K, V>()`, `new Array<T>(n)`, `new Set<T>()` (`misc.rs`). |
| M9-TS-3132 | Integration | `x[i]! += d`, `x[i]!++`, `m.get(k)![0]! *= 3`, `o.p!.n = 7`, `(x[i] as number) -= 1` (`misc.rs`). |
| M9-TS-3133 | Integration | Closures over `const [a, b] = ..` / `{ a, b } = ..` and `for (const [i, s] of xs.entries())` (`misc.rs`). |
| M9-TS-3134 | Integration | `[..."héllo"]`, `Array.from("a😀b")` (by code point), `Array.from(s, f)`, `for (const c of s)`, `Math.hypot(...xs)` (`misc.rs`). |
| M9-TS-3135 | Integration | `const hex = Color.hex`, `["#00ff00"].map(Color.hex)`, `Mathf.lerp` / `Mathf.clamp` as values (`tools/platypus_ts_tests/tests/engine_api/facade.rs`). |
| M9-TS-3136 | Integration | `ok ? [a, b] : []` and `[]` first: the empty array takes the other branch's type (`misc.rs`). |
| M9-TS-3137 | Integration | Field types found from `NaN`, `-Infinity`, `Math.PI`, `Number.MAX_SAFE_INTEGER`, `Math.sqrt(..)`, `new Int8Array(n).fill(x)`, `new Map<K, V>()`, `[] as T[]` in an object literal (`misc.rs`). |
| M9-TS-3138 | Integration | `new GameObject(name, cond ? { position, parent } : { position })` (`facade.rs`). |
| M9-TS-3140 | Integration | `interface Shape { name; area(); scaled(k) }` implemented by two classes: arrays, variables and parameters of the interface type call and read through it, equal bun's (`tools/platypus_ts_tests/tests/lang/ifaces.rs`, `bench/ifaces_cases.ts`). |
| M9-TS-3141 | Integration | A class, an object literal with methods and an arrow function property all go where one interface is expected (`ifaces.rs`). |
| M9-TS-3142 | Integration | `interface Animal extends Named`; a subclass instance in an `Animal[]`, overriding, a value of the extended interface passed where its parent is expected (`ifaces.rs`). |
| M9-TS-3143 | Integration | Optional interface members (`show?()`) read and called with `?.()`, and `face instanceof Fancy` narrowing an interface value to the class (`ifaces.rs`). |
| M9-TS-3144 | Integration | Writes through an interface (`g.level += 3`) to a field, an accessor pair and an object literal, with optional data members (`ifaces.rs`). |
| M9-TS-3145 | Integration | Interface values in a `Map`, in closures and filters, 40 objects built and collected in every GC mode (`ifaces.rs`). |
| M9-TS-3146 | Integration | An abstract class implementing two interfaces, `this` and `super.m()`, a method with a default parameter called through an interface with the argument left out, arrays of the interface inside objects (`ifaces.rs`). |
| M9-TS-3147 | Integration | Spread (and destructuring writes, JSON, `Object.keys`) of an interface implemented by classes is a compile error naming the interface (`ifaces.rs`). |
| M9-TS-3148 | Integration | A computed key in a style object, `style={{ [side]: 8 }}` with `side` a string-literal union (`tools/platypus_ts_tests/tests/ui/ui.rs`). |
| M9-TS-3149 | Integration | Tuple `.length`, `t[0] = x`, `t[1] += "z"`, `list[1]![0] = 9` on tuples of mixed types and arrays of tuples equal bun's (`tools/platypus_ts_tests/tests/lang/tuples.rs`, `bench/tuples_cases.ts`). |
| M9-TS-3150 | Integration | `const [first, ...rest] = tuple` (the rest is a tuple), `[...tuple]`, `[...tuple, 7]`, `f(...tuple)` into fixed parameters of different types (`tuples.rs`). |
| M9-TS-3151 | Integration | Tuple parameters (`([n, s], i) =>`, `function f([a, b]: [number, string])`), `for (const [n, s] of pairs)`, `.map(([k, v]) => ..)` (`tuples.rs`). |
| M9-TS-3152 | Integration | Destructuring assignment: swaps, `[p[0], p[3]] = [p[3], p[0]]`, `[n, s] = pair()`, `({ x, y } = o)`, defaults, `[first, ...rest] = xs`, element targets in nested arrays (`tuples.rs`). |
| M9-TS-3153 | Integration | A bubble sort and Fibonacci written with `[a, b] = [b, a + b]` swaps (`tuples.rs`). |
| M9-TS-3154 | Integration | Closure parameters of type `boolean` with defaults (`(flag = false, n = 1) =>`) left out at a call (`tuples.rs`). |
| M9-TS-3155 | Integration | `await Promise.all([num(3), str("x")])` over promises of different value types (and a plain value) gives a tuple, in order, with timers (`tools/platypus_ts_tests/tests/lang/promises2.rs`). |
| M9-TS-3156 | Integration | The tuple form of `Promise.all` rejects with the first failure (`promises2.rs`). |
| M9-TS-3157 | Integration | Top-level `await`: module code runs in order across awaits, a function declared after sees the module variables (`tools/platypus_ts_tests/tests/lang/tla.rs`, `bench/tla_cases.ts`). |
| M9-TS-3158 | Integration | Top-level awaits inside `for`, `if`, `for await` and `try/catch` (`tla.rs`). |
| M9-TS-3159 | Integration | Top-level `await` with classes, closures and a later function (`tla.rs`). |
| M9-TS-3160 | Integration | `const [a, b] = await Promise.all([p, q])` at the top level (`tla.rs`). |
| M9-TS-3161 | Integration | Only the code before the first top-level `await` has run when `ts_init` returns (`tla.rs`). |
| M9-TS-3162 | Integration | Top-level destructuring declarations: `const [a, b] = ..`, `const { p, q } = ..`, `let [m, s] = pair()`, `const [h, ...t] = ..` become module variables (`misc.rs`). |
| M9-TS-3163 | Integration | `f(...xs)` / `f(a, ...xs)` for a function value (the elements feed the parameters, null past the end), `new C(...xs)` and `rnd(...tuple)` equal bun's (`tools/platypus_ts_tests/tests/lang/misc.rs`). |
| M9-TS-3164 | Integration | The generated declarations are the ones games are written against: handle properties and options are `T \| null`, a property that is one of a few names reads as the union (`get type(): "directional" \| ..`, `set type(v: string)`), a namespace one is the union (`tools/platypus_build/tests/generated_dts.rs`). |
| M9-TS-3165 | Integration | `state[key] = !state[key]`, `counts[k] += n`, `counts[k]++` with `key: keyof typeof state` or a union of names equal bun's (`tools/platypus_ts_tests/tests/lang/tables.rs`, `bench/tables_cases.ts`). |
| M9-TS-3166 | Integration | Tables indexed by a tag: `NAMES[k]`, `TINTS[k]`, `Record<Tint, V>` over `keyof typeof TINTS`, `NAMES.warm = ..` (`tables.rs`). |
| M9-TS-3167 | Integration | `Record<string, V>` as a dictionary: a literal, `dict[k]`, `dict[k] = v`, `dict[k] += n`, `dict.name`, a missing key is `undefined` (`tables.rs`). |
| M9-TS-3168 | Integration | A `Record<"a" \| "b", V>` as a `Record<string, V>`: `(POSES as Record<string, number>)[name]`, assignment, then writes to the copy (`tables.rs`). |
| M9-TS-3169 | Integration | A key that is a parameter written as a union of some names indexes only the fields it can name, so the object may have fields of other types (`tables.rs`). |
| M9-TS-3170 | Integration | `(typeof NAMES)[number]` over `as const`, `(typeof TINTS)[Tint]`, optional tuple elements (`[number, number, "c"?]`), `s[i]` on a string, `Array.from({ length }, () => null)` as `(T \| null)[]` (`tables.rs`). |
| M9-TS-3171 | Integration | A prop typed `object` is a bag of style properties spread into `style` (`tools/platypus_ts_tests/tests/ui/ui.rs`). |
| M9-TS-3172 | Integration | `Pick<Ctx, ..>` of an interface that reaches the pick through its own members (`Ctx.scene: Effects`, `Effects.host: Host`) (`tools/platypus_ts_tests/tests/lang/utility.rs`). |
| M9-TS-3173 | Integration | A generic function with `T = void` (`under<void>(() => { n++; })`, `return f()` of a void call) (`tools/platypus_ts_tests/tests/lang/misc.rs`). |
| M9-TS-3174 | Integration | A generic function whose type argument appears only as the result of a closure that returns nothing (`under(root, () => this.build())`) equals bun's (`tools/platypus_ts_tests/tests/lang/originals.rs`, `bench/originals_cases.ts`). |
| M9-TS-3175 | Integration | Unions of different types: `number \| [number, number]`, `number \| string \| string[]`, narrowing by `typeof`, `Array.isArray`, `?:`, early `return`, and `typeof u` on a union equal bun's (`originals.rs`). |
| M9-TS-3176 | Integration | A written return type on an array callback (`rows.map(([a, b]): Star => ({ .. }))`) with spreads of the result into a typed array literal (`originals.rs`). |
| M9-TS-3177 | Integration | `ReturnType<typeof store<string>>`, `ReturnType<typeof f>`, `Parameters<typeof f>`, `Exclude`, `Extract`, `NonNullable<typeof local>`, `Awaited` equal bun's (`originals.rs`). |
| M9-TS-3178 | Integration | `new (a.constructor as new (n: number) => T)(len)` for typed arrays and classes inside a generic arrow declared in a function equals bun's (`originals.rs`). |
| M9-TS-3179 | Integration | A constant object whose methods call the constant (`sfx.play` calls `sfx.preload`) equals bun's (`originals.rs`). |
| M9-TS-3180 | Integration | A getter in an object literal is evaluated on each read, also when the object it reads is set after the literal (`originals.rs`). |
| M9-TS-3181 | Integration | `(name && lookup(name)) || fallback` with a string and an object equals bun's (`originals.rs`). |
| M9-TS-3182 | Integration | `Partial<Record<Name, V>>` over a union of 53 names is a dictionary: reads, missing keys (`originals.rs`). |
| M9-TS-3183 | Integration | A union-typed value keeps its union in an object literal (`indexOf(state.mode)`), `Map<Sfx, V>.keys()` feeds a function taking `Sfx`, a cycle through `MODES` equals bun's (`originals.rs`). |
| M9-TS-3184 | Integration | `pop` / `shift` over an array of handles give a handle or `undefined` (`tools/platypus_ts_tests/tests/engine_api/originals_engine.rs`, `bench/originals_engine.ts`). |
| M9-TS-3185 | Integration | `LineRenderer2D.points` reads and writes as a property (`originals_engine.rs`). |
| M9-TS-3186 | Integration | `new Color(...rgba)` and `new Color(...rgb)` from arrays: a missing alpha is 1 (`originals_engine.rs`). |
| M9-TS-3187 | Integration | `Mesh.createFlat` and `setFlat` with only some of the lists (`originals_engine.rs`). |
| M9-TS-3188 | Integration | An engine enum string meets a program's literal union: `RenderSettings.fogMode` read into a `FogMode` variable, a table over `FogMode \| "off"`, `MODES.indexOf(state.mode)` (`originals_engine.rs`). |
| M9-TS-3189 | Integration | Handles as `Map` values, `Map` keys and `Set` members (`originals_engine.rs`). |
| M9-TS-3190 | Integration | `Object.keys` / `values` / `entries` as values, `for (const k in o)`, `Object.fromEntries` and `"b" in R` over a `Record<Union, V>` equal bun's (`tools/platypus_ts_tests/tests/lang/leftovers.rs`, `bench/leftovers_cases.ts`). |
| M9-TS-3191 | Integration | A `Partial<Record<Tag, V>>`: assignment of a missing property, `in`, `delete o.k`, `keys`, `values`, `entries` and `o.k === undefined` equal bun's (`leftovers.rs`). |
| M9-TS-3192 | Integration | A `Record<string, V>` dictionary: `delete`, `key in d` with a run-time key, `keys`, `values`, `entries`, `Object.fromEntries`, `for ... in` equal bun's (`leftovers.rs`). |
| M9-TS-3193 | Integration | `["a", "b"] as const` arrays are literal unions: `for ... of` into a union parameter, `map(f)`, `indexOf`, `includes`, `NAMES[0]`, mixed `as const` tuples equal bun's (`leftovers.rs`). |
| M9-TS-3194 | Integration | `xs.flat(depth)` with a depth that is a variable or a constant equals bun's (`leftovers.rs`). |
| M9-TS-3195 | Integration | `function f(...args: [string, number])` and `[number, string?]`: calls with arguments and with a spread tuple equal bun's (`leftovers.rs`). |
| M9-TS-3196 | Integration | A generic function given `["a", "b"] as const` and a `string` (`next(MODES, current)`): `T` is `string`, the array is converted, a union-typed result is a member (`leftovers.rs`). |
| M9-TS-3197 | Unit | The window helpers of the facade (`.on(`, `.emit(`, `broadcast`) are added only for a program that names `Window` (`tools/web_ui_ts/src/lower/facade.rs`). |
| M9-TS-3198 | Integration | `input.gamepads()` gives pads with `buttons` and `axes` by name; `input.on("gamepadconnected", e => ..)` gets `{ gamepad }` (`tools/platypus_ts_tests/tests/engine_api/originals_engine.rs`). |
| M9-TS-3199 | Integration | `Light.measureIlluminance` stays pending until a physics step, then equals `Light.illuminanceAt` without colliders (`originals_engine.rs`). |
| M9-TS-3200 | Integration | A closure given to `Physics.afterNextStep` runs once, after the next step (`originals_engine.rs`). |
| M9-TS-3201 | Integration | The fog keys of a scene file's `renderSettings` apply (with defaults for missing keys) and are saved, as `scenes.ts` has them (`tools/platypus_ts_tests/tests/engine_api/render_native.rs`). |
| M9-TS-3202 | Integration | An importer of a module with a top-level `await` runs after it has finished: `b1,b2,main sees 7`, equal to bun running the files as ES modules (`tools/platypus_ts_tests/tests/lang/tla_modules.rs`, cases in `bench/tla_modules_cases.txt`). |
| M9-TS-3203 | Integration | A sibling that does not import the pending module runs while it waits (`b1,c,b2,main 3`), equal to bun (`tla_modules.rs`). |
| M9-TS-3204 | Integration | Two awaiting siblings overlap (`slow1,fast1,fast2,slow2,main 11`), equal to bun (`tla_modules.rs`). |
| M9-TS-3205 | Integration | A chain leaf, mid, main waits all the way up while an unrelated module runs (`leaf1,other,leaf2,mid 3,main 106`), equal to bun (`tla_modules.rs`). |
| M9-TS-3206 | Integration | Modules without a top-level `await` keep import order and the bundle has no module markers (`tla_modules.rs`). |
| M9-TS-3207 | Integration | The entry awaits after awaiting imports, equal to bun (`tla_modules.rs`). |
| M9-TS-3208 | Unit | Module markers are written only when some module has a top-level `await` (`tla_modules.rs`). |
| M9-TS-3209 | Integration | A rejected top-level `await` fails the startup with the module path and the error text (`tla_modules.rs`). |
| M9-TS-3210 | Integration | While a module waits the startup is pending and names it (first in start order); it is done after the event loop (`tla_modules.rs`). |
| M9-TS-3211 | Integration | `register` before and after an `await` records classes in call order; the startup is pending in between (`tools/platypus_ts_tests/tests/lang/startup.rs`). |
| M9-TS-3212 | Integration | `register` in `if` / `else`, a function called from a loop, and twice for one class: only the calls that run register, a class keeps its first place (`startup.rs`). |
| M9-TS-3213 | Integration | `register({ A, B }, { spawn: false })` and `{ spawn }` with a run-time value are recorded per class (`startup.rs`). |
| M9-TS-3214 | Integration | `register` of an unknown name, of a variable and of an expression are compile errors that say so; a program's own `register` function is left alone (`startup.rs`). |
| M9-TS-3215 | Integration | Each run of the top level starts with no registrations (`startup.rs`). |
| M9-TS-3216 | Integration | `for (const i in xs)` over an array gives the indices as strings (`"0"`, `"1"`), with `continue`, an empty array and `i + 1` string concatenation, equal to bun (`tools/platypus_ts_tests/tests/lang/lang2.rs`, cases in `bench/lang2_cases.ts`). |
| M9-TS-3217 | Integration | `Object.assign` into a `Record<string, V>` and a `{ [k: string]: V }` from objects and dictionaries, and into an object from several sources, equals bun (`lang2.rs`). |
| M9-TS-3218 | Integration | An object literal with `get v()` and `set v(n)`: writes call the setter, `+=` reads the getter and calls the setter, plain properties stay plain, equal to bun (`lang2.rs`). |
| M9-TS-3219 | Integration | A narrowing (`typeof u === "number"`) holds inside closures over a `const` or a never-assigned parameter, including non-inlined callbacks (`reduce`) and function expressions, equal to bun (`lang2.rs`). |
| M9-TS-3220 | Integration | A `let` that is reassigned does not keep a narrowing inside a closure (the closure reads the tag), equal to bun (`lang2.rs`). |
| M9-TS-3221 | Integration | `"radius" in s` narrows a union of object interfaces, object literals pick their member by their keys, equal to bun (`lang2.rs`). |
| M9-TS-3222 | Integration | `p instanceof Cat` narrows and tests a union of classes, also in an arrow function, equal to bun (`lang2.rs`). |
| M9-TS-3223 | Integration | `!v` / `if (v)` on unions (`number \| string \| number[] \| null`, `string \| Pt`, `number \| number[]`) test the member held (0, "" and null are false) and the falsy branch narrows to the members that can be falsy, equal to bun (`lang2.rs`). |
| M9-TS-3224 | Integration | `flat(depth)` with a depth variable that reaches the full flattening (2, 10, `Infinity`) equals bun (`lang2.rs`). |
| M9-TS-3225 | Integration | (retired: `flat(depth)` no longer throws, see `M9-TS-3313..3315`.) |
| M9-TS-3301 | Integration | Every style property of the `web_ui_dom::tables` table is applied by `apply_style` (each keyword of its type, a number where the type takes one, a free string where it takes one) and resetting it is accepted (`crates/web_ui_dom/tests/ui_tables.rs`). |

| M9-TS-3302 | Integration | Every `"camelCase" =>` name `apply_style` matches in `style.rs`, `text_style.rs` and `paint.rs` is in the style table (`ui_tables.rs`). |

| M9-TS-3303 | Integration | Style names are unique, named unions exist, and every cursor keyword applies (`ui_tables.rs`). |

| M9-TS-3304 | Integration | Lengths take every unit of `LENGTH_UNITS` (resolved by the tree) and each shorthand of `SHORTHANDS` applies together with its longhands (`ui_tables.rs`). |

| M9-TS-3305 | Integration | Attributes are handled as their scope says: `Html` by `Attrs::set`, `Svg` by SVG elements only, `Core` and `Compat` rejected by `Attrs::set`; every name `Attrs::set` matches is declared (`ui_tables.rs`). |

| M9-TS-3306 | Integration | Every element of `ELEMENTS` and `SVG_KINDS` can be created; components map to their tags (`ui_tables.rs`). |

| M9-TS-3307 | Integration | Every event field reads the slot (or flag, or string) `UiEvent::script_args` fills (`ui_tables.rs`). |

| M9-TS-3308 | Integration | Every `on*` prop names a real `EventKind`, capture variants resolve, `onGotPointerCapture` is not a capture prop, and every event type without a prop is a transition, animation or drag one (`ui_tables.rs`). |

| M9-TS-3309 | Unit | The generated UI declarations parse as a `.d.ts` and list every style property, attribute, event prop, element, component and hook of the tables, with docs and the formatter's union layout (`tools/web_ui_ts/src/ui_dts.rs`). |

| M9-TS-3310 | Unit | The compiled prelude has a `UiEvent` field per event field with the slot expressions, an alias per event interface, and the module export lists come from the tables (`ui_dts.rs`). |

| M9-TS-3311 | Unit | `onFocus` / `onBlur` / `onBlurCapture` / `onChange` / `onGotPointerCapture` lower to `focusin` / `focusout` / `focusout:capture` / `input` / `gotpointercapture` handlers (`tools/web_ui_ts/src/lower/jsx.rs`). |

| M9-TS-3312 | Unit | Capitalised components stand for the tags of the element table (`jsx.rs`). |
| M9-TS-3313 | Integration | `xs.flat(d)` of a `number[][]` with a run-time depth (0, 1, 5, -3, NaN, 0.9, 1.7, Infinity) gives `(number \| number[])[]` holding exactly that many levels, equal to bun (`tools/platypus_ts_tests/tests/lang/lang3.rs`, cases in `bench/lang3_cases.ts`). |
| M9-TS-3314 | Integration | The same for `number[][][]` and `string[][][]`, narrowing the union elements with `typeof` / `Array.isArray` and reading `.length` of a union of arrays, equal to bun (`lang3.rs`). |
| M9-TS-3315 | Integration | A constant depth keeps its exact result type (`flat()` is `number[][]`, `flat(2)` and `flat(Infinity)` are `number[]`, `flat(0)` the same nesting), equal to bun (`lang3.rs`). |
| M9-TS-3316 | Integration | `xs.flat(depth) as number[]` with a depth that does not reach the numbers throws a `TypeError` naming the flat depth (`lang3.rs`; no bun comparison, bun returns the wrong type). |
| M9-TS-3317 | Integration | Methods, `get` / `set` accessors and compound writes in an object literal use `this` as the literal's object (`this.n++`, `this.n += k`, `this.double = 20`, a getter reading another field), equal to bun (`lang3.rs`). |
| M9-TS-3318 | Integration | `this` in literal methods when the type is declared (an interface returned from a factory), in two objects made by the same code, in a nested literal, in an arrow inside a method and in a loop over `this.list`, equal to bun (`lang3.rs`). |
| M9-TS-3319 | Integration | `Object.assign(obj, dictionary)` copies the entries whose keys are fields of `obj` by name at run time, with several sources and an unknown key skipped (a once-per-site dev warning), equal to bun on the known fields (`lang3.rs`). |
| M9-TS-3320 | Integration | `{ x: 0, y: 0, ...dict }` into an object type copies by key; `{ ...dict, z: 1 }` and `{ ...copy, ...{ q: 2 } }` into a `Record<string, number>` make dictionaries, equal to bun (`lang3.rs`). |
| M9-TS-3321 | Integration | `Object.keys` / `values` / `entries` of an object and `b[k as keyof Box]` over the keys equal bun (`lang3.rs`). |
| M9-TS-3322 | Integration | A dictionary value assigned into a field of another type throws a `TypeError` naming the key and the struct (`lang3.rs`; no bun comparison). |
| M9-API-1621 | Integration | `&[String]` and `Vec<String>` parameters: the shim reads a script array of strings (null is empty), the manifest type is `strings`, the declaration `string[]` (`crates/ts_api/tests/records_enums.rs`). |
| M9-TS-3323 | Integration | A compiled program passes `string[]` (also empty, with non-ASCII text, a mapped array) to `&[String]` / `Vec<String>` parameters of a host function, equal to bun with a JS stand-in (`lang3.rs`, `bench/lang3_prelude.js`). |
| M9-TS-3324 | Integration | `onFocus` / `onBlur` / `onFocusCapture` / `onBlurCapture` in a compiled game driven by a real `Interaction` (`Input::Focus`, `Blur`, Tab): `focusin` / `focusout` bubble from the input to the form, capture runs first, `relatedTarget` names the other element (`ui.rs`, `bench/ui.ts`). |
| M9-TS-3325 | Integration | `onTransitionRun` / `Start` / `End` / `Cancel` in a compiled game: `propertyName` (kebab-case), `elapsedTime` in seconds and an empty `pseudoElement`, from a transition driven by `Input::Refresh` (`ui.rs`). |
| M9-TS-3326 | Integration | `onAnimationStart` / `Iteration` / `End` in a compiled game with `animationName` and the spec's `elapsedTime` (`ui.rs`). |
| M9-TS-3327 | Integration | Drag and drop in a compiled game: one `dataTransfer` from `dragstart` to `dragend` (`setData` / `getData` / `types` / `dropEffect`), `dropped`, an unaccepted drag, and files dragged in from the system as `dataTransfer.files` with their names (`ui.rs`). |
| M9-TS-3328 | Integration | `onMouseEnter` / `onMouseLeave` / `onMouseMove` in a compiled game (non-bubbling events still run the target's handlers); a non-bubbling `scroll` does not reach the parent's `onScroll` (`ui.rs`). |
| M9-TS-3329 | Unit | `EventKind::ALL` lists every event type (an exhaustive `match` stops compiling when one is added) (`crates/web_ui_dom/tests/ui_tables.rs`). |
| ~~M9-TS-3330~~ | Unit | The `on*` props of the tables are exactly those `HANDLERS` of `js/react/src/events.ts` runs per event type, and the non-bubbling types agree (`ui_tables.rs`). (removed 2026-10-28: QuickJS removed) |
| M9-TS-3331 | Unit | The slots of `propertyName` / `animationName` / `elapsedTime` / `relatedTarget` / `dropped` / `dataTransfer` read what `UiEvent::script_args` fills (`ui_tables.rs`). |
| M9-TS-3332 | Integration | Focus events from `Interaction` reach native reconciler handlers (capture, bubble, `relatedTarget` in `data[9]`), and a non-bubbling `scroll` stays on its element (`crates/web_ui_react/tests/reconcile.rs`). |
| M9-TS-3333 | Integration | `cols` sizes a textarea (8 px per character, CSS wins); `title` and `type` are kept (type lower-cased) and match `[title=..]` / `input[type=password]` selectors, also after a change (`crates/web_ui_dom/tests/editor.rs`). |
| M9-TS-3334 | Unit | The compiled `UiDataTransfer` has every member of the declared `PlatypusDataTransfer`, and the alias and the declaration exist (`tools/web_ui_ts/src/ui_dts.rs`). |
| M9-API-1622 | Unit | An `enums(extern X = ..)` enum adds no second set of symbols or manifest entry (the declaring namespace lists it once, the other names `enum:X`); an explicit variant name wins; `aliases(..)` and the helpers exist (`crates/ts_api/tests/enums_nullables.rs`). |
| M9-API-1623 | Integration | `Option<f64>` / `Option<V>` / `Option<String>` cross the C ABI with NaN, NaN fields and the `ts_api_result_none()` flag, both ways; the manifest says `opt:f64`, `opt:value:V`, `opt:string` (`enums_nullables.rs`). |
| M9-API-1624 | Unit | An `Option<Enum>` parameter is none for -1 or an unknown index (a setter changes nothing); a `Vec<Enum>` result is the count and the indexes in the result buffer; the explicit-name converters (`enums_nullables.rs`). |
| ~~M9-API-1625~~ | Integration | QuickJS: an enum takes and gives names, an unknown name is a `TypeError`, `Option` results are `null`, an object or `null` sets an optional value, `Enum.name(i)` / `.parse(s)` exist, an alias is the same global (`enums_nullables.rs`). (removed 2026-10-28: QuickJS removed) |
| M9-API-1626 | Unit | `#[nullable(undefined)]` is `"nullable":true,"undefined":true` in the manifest JSON, on a function and on a class property (`enums_nullables.rs`). |
| M9-API-1627 | Integration | The engine enums from QuickJS (`FogMode`, `VolumeDetail`, `FilterMode`, `TextureWrapMode`, `PrimitiveType`, `PrimitiveMesh`, `FullScreenMode`, `ShadowQualityMode`, `WindowStyle`, `LoadSceneMode`, `AnimatorController`): names in and out, `Enum.name` / `parse`, unknown names throw a `TypeError` (`crates/platypus_native/tests/enums.rs`). |
| M9-API-1628 | Integration | The engine nullables from QuickJS are `null` when none and take `null`: `fixedExposure`, `Camera.main`, `Window.focused` / `find` / `at` / `byHandle` / `parent`, `openError`, `LineRenderer2D.fillColor` (`enums.rs`). |
| M9-TS-3340 | Integration | Compiled code with every GC mode: enum constants and dynamic strings, an unknown name changes nothing, `Texture.create(.., { filterMode, wrapMode })` defaults, `Record<FullScreenMode, number>` indexed by `Screen.supportedFullScreenModes`, `PrimitiveType.Cube`, `PrimitiveMesh`, `Camera.main === undefined`, `fixedExposure` and `fillColor` set and `null`, `AnimatorController` (`tools/platypus_ts_tests/tests/engine_api/facade.rs`, `bench/facade.ts`). |
| M9-API-1629 | Integration | QuickJS gets `Screen.windowSize`, `currentResolution`, `resolutions` and `Animator.getCurrentAnimatorStateInfo()` (a record with a string field) as plain objects and arrays of them (`crates/platypus_native/tests/enums.rs`). |
| M9-API-1630 | Integration | A record with a `string` field: the numbers go to the result buffer and the strings to the string list, in field order, element after element for a list; manifest field type `string` (`crates/ts_api/tests/enums_nullables.rs`). |
| M9-API-1631 | Integration | `#[options(name = "PokeOptions", only)]`: the manifest has `optionsName`, `optionsOnly` and the parameter docs from the `/// key: text` lines (they leave the function's doc) (`enums_nullables.rs`). |
| M9-TS-3341 | Integration | Compiled code with every GC mode: `Screen.windowSize`, `currentResolution`, `resolutions` and `Animator.getCurrentAnimatorStateInfo()` come back as objects (records with number and string fields, lists of records) (`tools/platypus_ts_tests/tests/engine_api/facade.rs`). |
| M9-TS-3342 | Unit | A named options object is an `interface` with the parameter docs (a handle key also takes `null`), `options?: Name` is the signature, `only` drops the positional form, array parameters are `readonly`, the module re-exports the name (`tools/web_ui_ts/src/types_dts.rs`). |
| M9-API-1632 | Integration | An `Option<Record>` parameter and result travel as JSON text: optional keys, `null` for a nested option, a value class as an array or an object, an enum by name, `pairs`, a script key (`as "label"`); a missing required key, a wrong type or an unknown enum name is reported and is none; the manifest says `opt:record:R` and `opt:opt:like:V` / `opt:list:pair` / `opt:string` for the fields (`crates/ts_api/tests/enums_nullables.rs`). |
| M9-API-1633 | Integration | `RenderSettings.heightFog` / `skybox` / `bloom` / `autoExposure` / `volumetricFog` from QuickJS take an object or `null` and read back as objects (colour instances, `null` for no sun, the curve as pairs, the defaults of keys left out); a bad object is ignored (`crates/platypus_native/tests/enums.rs`). |
| M9-TS-3343 | Integration | Compiled code with every GC mode: the same properties from literals, a variable of the game's own interface and `cond ? { .. } : null`, a key written as `null` differs from one left out (`sunDirection`), the values read back (`tools/platypus_ts_tests/tests/engine_api/facade.rs`). |
| M9-TS-3344 | Integration | `JSON.parse(f())` of a text a call returns survives collections: the operand is held in a local while the parser allocates (every GC mode) (`tools/platypus_ts_tests/tests/stdlib/json.rs`, `bench/json.ts`). |
| M9-API-1634 | Integration | Lists of handles, numbers and values from QuickJS: `SkinnedMeshRenderer.bones`, `Cloth.sphereColliders` / `capsuleColliders` / `pins`, `Camera.layerCullDistances` are properties whose setter replaces the list and whose getter is a copy; `Cloth.pinBox` takes a record or `null`; a wrong class or a non-array is a `TypeError` (`crates/platypus_native/tests/lists.rs`). |
| M9-API-1635 | Integration | `Vec<Handle>` results from QuickJS: `Scene.getRootGameObjects()`, `Sprite.grid(.., pivot?, pixelsPerUnit?)` (a left-out pivot or pixels-per-unit keep the sprite's own) (`crates/platypus_native/tests/lists.rs`). |
| M9-TS-3350 | Integration | Compiled code with every GC mode: the same list properties (`bones`, cloth colliders / pins / `pinBox`, `layerCullDistances`, `getRootGameObjects()`, `QualitySettings.names`, a `Vector2Like[]` setter fed a `Vector3`); a setter replaces (`tools/platypus_ts_tests/tests/engine_api/facade.rs`, `bench/facade.ts`). |
| M9-API-1636 | Integration | `#[subscription(off = ..)]` functions from QuickJS (`Assets.onChanged`, `Application.onFocusChanged`, `Screen.onChange`, `QualitySettings.onLevelChanged`, `SceneManager.onSceneLoaded` / `onSceneUnloaded` / `onActiveSceneChanged`) return a function; calling it (twice) stops the listener (`crates/platypus_native/tests/subscriptions.rs`). |
| M9-TS-3351 | Integration | Compiled code with every GC mode: the same listeners return an unsubscribe function written by the compiler over the token-returning native (`tools/platypus_ts_tests/tests/engine_api/facade.rs`, `bench/facade.ts`). |
| M9-API-1637 | Integration | `#[promise]` functions from QuickJS: `SceneManager.loadSceneAsync` and `Prefab.load` return a real `Promise` that the engine settles in the tick the host loads the file (`finish_load` + `dispatch`), and rejects with an `Error` for a file that cannot be read or parsed (`crates/platypus_native/tests/subscriptions.rs`; the compiled side is `M9-API-1512`, `1513`, `1517` in `crates/platypus_app/src/native.rs`). |
| M9-API-1638 | Integration | `Texture.whenLoaded()` from QuickJS resolves when the host reports the load (`texture_loaded`), at once for a loaded texture, and rejects with an `Error` when loading failed (`crates/platypus_native/tests/subscriptions.rs`). |
| M9-API-1639 | Integration | Lists of records and records that hold handles from QuickJS: `LODGroup.setLODs(levels)` (`renderers: MeshRenderer[]`), `ParticleSystem.bursts` (optional `cycles` / `interval`), `colorOverLifetime`, `sizeOverLifetime`, `shape` (keys left out keep their values); a non-array or a wrong handle is a `TypeError` (`crates/platypus_native/tests/lists.rs`). |
| M9-API-1640 | Integration | Records hold lists of numbers (`Vec<f64>`, `list:f64`) and of records (`Vec<R>`, `records:R`, optional too) (`crates/ts_api/tests/record_lists.rs`). |
| M9-API-1641 | Integration | `#[options(.., object)]`: the manifest says `optionsObject` (and `#[global]`: `global`). |
| M9-API-1642 | Unit | A class function declared twice under one script name is in the manifest twice, in declaration order (the compiler picks by the argument types). |
| M9-API-1643 | Integration | `#[setter(prop)]` is another version of a property setter (the manifest has both) and `#[constructor]` marks the positional constructor (`crates/ts_api/tests/record_lists.rs`). |
| M9-API-1644 | Integration | Gamepads from QuickJS: `input.gamepads()` is a list of records whose `buttons` / `axes` are dictionaries in order (standard names, 0 when not reported); `input.on(type, f)` (`#[subscription(.., json = ..)]`) passes the event as JSON text and returns a stop function (`crates/platypus_native/tests/services.rs`). |
| M9-TS-3352 | Integration | Compiled code with every GC mode: the same lists of records through JSON text with handles as ids (`bench/facade.ts` `recordLists`, `tools/platypus_ts_tests/tests/engine_api/facade.rs`). |
| M9-TS-3353 | Integration | Compiled code with every GC mode: `Camera.screenToWorldPoint`, `horizontalFieldOfView` (read and write) and `rect` are native (an 800x600 window, a 90 degree camera) (`tools/platypus_ts_tests/tests/engine_api/facade.rs`, `bench/facade.ts` `cameraMaths`). |
| M9-TS-3354 | Integration | Compiled code with every GC mode: `Mesh.create` takes one object (any value with the keys; `#[options(.., object)]`): bone influences become four indices and weights per vertex, bind poses 16 numbers each (`tools/platypus_ts_tests/tests/engine_api/facade.rs`, `bench/facade.ts` `skinnedMesh`). |
| M9-TS-3355 | Integration | Compiled code with every GC mode: `AnimatorController` builds with descriptions (`addParameter(name, type)`, `addState(name, clip | blendSpec, opts)`, `addTransition(spec)`; records with nested record lists) next to the handle forms of the same names (a class function declared twice: the version is picked by the argument types) (`bench/facade.ts` `animatorController`, `tools/platypus_ts_tests/tests/engine_api/facade.rs`). |
| M9-TS-3356 | Integration | Compiled code with every GC mode: `addStyleSheet`, `removeStyleSheet` and `loadFont` are globals of the namespace `UiResources` (`#[global]`); `loadFont` takes one `FontFace` object, a literal or a variable, with the weight and style left out (`bench/facade.ts` `uiResources`, `tools/platypus_ts_tests/tests/engine_api/facade.rs`). |
| M9-TS-3357 | Integration | Compiled code with every GC mode: `Scene.serialize()` is a record with a list of records (JSON text) and `toJson()` the whole scene as text (`bench/facade.ts` `sceneSummary`). |
| M9-TS-3358 | Integration | Compiled code with every GC mode: `new Material(color, emission, ..)` is a `#[constructor]`, `Sprite.create(texture, rect | null, pivot, ppu)` a second version of the static, `startSize = [2, 5]` / `startColor = [a, b]` / the options form a second version of the setter (`bench/facade.ts` `constructors`, `sprites`, `particlesAndPoints`). |
| M9-TS-3359 | Integration | Compiled code with every GC mode: `Random.pick(items)` is a compiler built-in (declared in `tools/web_ui_ts/src/builtins.rs`, lowered to `items[Random.rangeInt(0, length)]`) over lists of strings, booleans and objects; an empty list gives `undefined` (`bench/facade.ts` `picksOfEveryKind`). |
| M9-API-1645 | Integration | Compiled code with every GC mode: the light meter is native (`crates/platypus_render_api/src/light_meter.rs`): `Light.illuminanceAt(point, normal?)` faces the normal (nothing facing away) and `Light.measureIlluminance` (`#[promise]`, resolved after the next physics step) counts a collider between the point and the light as a shadow (`bench/originals_engine.ts` `startShadowed`, `tools/platypus_ts_tests/tests/engine_api/originals_engine.rs`). |
| M9-API-303 | Unit | `Callback::same_as` and `Listeners::remove_callback` remove a listener by the function given (web-ui `ts_api/tests/callbacks.rs`); `WAPI-FS-06`: `document.removeEventListener("fullscreenchange", f)`. |
| M9-API-1646 | Unit | The engine writes the named-event envelope (`window::event_text`, `emitJson`, `Window.emitAllJson`, empty names refused) and settles the promises of `requestJson` / `askJson` itself (reply, `no answer for`, refusal at once, timeout; `onReplyJson` listeners never see them); `Window.eventNameError` names what the typed calls throw (web-ui `web_api_window/tests/messages.rs`). |
| M9-TS-3360 | Unit | The compiler built-ins table (`tools/web_ui_ts/src/builtins.rs`): the `Component` declaration has every hook the host calls, with the parameter its thunk passes (`components::hook_param`), and names the contact hooks; every top-level entry declares the name it is listed under. |
| M9-TS-3361 | Integration | Compiled code with every GC mode: `Application.args` is the host's arguments after `--` (a copy each read) and `Application.quit(code)` asks to quit with a whole exit code (0 by default, `2.7` is 2); declared `args: string[]` and `quit(exitCode?: number)` (`tests/engine_api/app.rs`). |
| M9-TS-3362 | Integration | `scrollIntoView`, `scrollTo` and `scrollBy` on a ref in compiled code, positional and with the DOM's option objects, give the host's node commands with the DOM's defaults (`block: "start"`, `inline: "nearest"`, `behavior: "auto"`; `scrollTo` keeps a left-out axis) (`tests/ui/ui.rs`, `bench/ui.ts` `ScrollCalls`). |
| M9-TS-3363 | Unit | The spans of a program that are not code (string literals, template text, JSX text, comments) are found by parsing; text-level passes (window message glue, `Temporal.` names, `WeakRef` classes, native aliases) leave them alone (`tools/web_ui_ts/src/lower/literals.rs`). |
| M9-TS-3364 | Integration | `input.on` in compiled code hears every kind `js/engine`'s `InputEvents` has: `keydown` / `keyup` with `code`, `key` and `repeat`, `gamepadbuttondown` with `button` and `gamepad`, `gamepadaxis` with `axis` and `value`; the returned function stops a listener (`tests/engine_api/app.rs`). |
| M9-TS-3365..3379 | Integration | The TypeScript of the md-reader and launcher examples, compiled with every GC mode and compared with bun (`bench/readers_cases.ts`, `tests/lang/readers.rs`): an intersection with a recursive union alias, a tag test narrowing a field whose type differs per variant (`if`, `switch` with grouped cases), `filter(Boolean)` / `Boolean(x)`, function declarations hoisted in a body, `x \|\| null` and `s ?? 1` as a `string \| number` (`Number`, templates), closures inferring `null`-then-value results and default-parameter types, `-1 \| 1`, `new Set(set)` / `new Map(map)`, `find` over a tuple of literals, `re.exec(s)?.[0]` and `RegExpExecArray`, strings mentioning `Temporal.` / `class` / `.request<..>(` keeping their text, literal unions from and to strings that may be missing, `id<F>(f: F)` inferring a closure type, a copy where `T \| null` goes keeping null, `clearTimeout(undefined)`. |
| M9-TS-3380 | Integration | A callback ref (`ref={(el) => ..}`) in compiled code is called with the element, with null and the element when a re-render brings a new function, and with null when the element goes (`tests/ui/ui.rs`, `bench/ui.ts` `CallbackRef`). |
| M9-TS-3381 | Integration | `<Fragment key>` siblings in a list, components returning text, nothing or a list (`ReactNode`, `JSX.ElementType`), a component that renders itself with no written return type, and `memo(function Name(..) {..})` (`tests/ui/ui.rs`, `bench/ui.ts` `nodesApp`). |
| M9-TS-3382 | Integration | `useSyncExternalStore` re-renders when its store says it changed, and `useState` holds a string-literal union (`tests/ui/ui.rs`, `bench/ui.ts` `Themed`). |
| M9-TS-3383 | Integration | `project.json`'s `prebuild` command runs in the game folder before compiling (a generated module the entry imports), `--no-prebuild` skips it, and a failing command stops the build with its text (`tools/platypus_build/tests/cli.rs`). |
| M9-TS-3384 | Integration | A value-class key of an options object takes a plain object (`Material.create({ mainTextureScale: { x: 4, y: 2 } })`: declared `Vector2Like`), and a controller's `addParameter(name, "bool", true)` takes a flag default (`bench/facade.ts` `whiteRoomShapes`). |
| M9-TS-3385 | Integration | `find` and `reduce` over arrays of engine handles (a miss is `undefined`), `getComponent(Animation)?.destroy()` (then `undefined`), and `Model.materials` / `Model.animations` lists, empty before the model loads (`bench/facade.ts` `whiteRoomShapes`). |
| M9-TS-3386 | Integration | `reduce` / `reduceRight` with no initial value start from the first (last) element, over numbers, strings and objects; an empty array throws a `TypeError` (`bench/leftovers_cases.ts`, compared with bun). |
| M9-TS-3387 | Integration | Compiled code with every GC mode: `MeshRenderer.isVisible` and `SkinnedMeshRenderer.isVisible` are false until the host reports a frame, asking starts the watch (`watched_renderers`), the report (`set_seen_renderers`) answers each apart; `RenderStats.shadowCasters` reads the host's count (`bench/render_native.ts`). |
| M9-TS-3389 | Integration | The JIT line table (`Game::line_table`) is ascending and covers the source lines of a compiled function, from `Stmt::Line` markers and Cranelift source locations (`lang/debug_lines.rs`). |
| M9-TS-3413 | Unit | `platypus-build build` writes `build/game.pdebug` (format, hash of the bundled source, where each file starts) and the host reads it: bundle lines map to `file:line` (`crash.rs`). |
| M9-TS-3390 | Integration | On Windows the JIT registers x64 unwind tables for compiled functions (`web_ui_ts::unwind`), so the system can walk a stack through them: `is_registered` (`lang/debug_lines.rs`). The call stack a crash report prints from it (`crash.rs` `game_stack`) is not tested automatically. |
| M9-TS-3391 | Integration | A scan of the stack from inside an engine call (`unwind::stack_words`) finds the return addresses of the compiled game frames in call order (`lang/game_stack.rs`, Windows x64). Checked by hand end to end too: a null dereference in a game gives `src/main.ts` lines 7, 11, 15 and 20 in the crash report. |
| M9-TS-3392 | Integration | A compiled function with a frame of tens of kilobytes (a 6000-row top-level table) probes the stack pages it passes (`enable_probestack`, inline), so it runs on a fresh thread stack; without probes it jumped Windows' guard page and crashed Zombie Horders at start-up about one run in five (`lang/big_frame.rs`). |
| M9-TS-3393 | Integration | A debug build stops at a breakpoint's line, reports it, and runs to the end after `continue` (`lang/debugger.rs`). |
| M9-TS-3394 | Integration | Step over runs a call through, step in enters it, step out returns to the caller's next statement (stack-pointer comparison). |
| M9-TS-3395 | Integration | `pause` stops a running loop at one of its lines, and `detach` lets it finish. |
| M9-TS-3396 | Integration | A debug build nobody is debugging runs to its result without stopping. |
| M9-TS-3397 | Unit | The host's debugger answers malformed or out-of-state commands with an `error` line; `DebugInfo::bundle_line` maps a file and line to the bundle (`debugger.rs`, `crash.rs`). Checked live too: break, over, in, out, continue, detach over a socket, and breakpoints after a hot reload. |
| M9-TS-3398 | Unit | A DAP session over in-memory streams: `initialize` (and the `initialized` event), `attach`, `setBreakpoints` for an unknown file (answered, not verified), `configurationDone`, `threads`, `stackTrace` with nothing stopped, an unsupported request (`success: false`), `disconnect` ends the session (`dap.rs`). |
| M9-TS-3399 | Integration | A DAP client against the real host (windowless bench run): the game waits for `configurationDone`, stops at the breakpoint, `stackTrace` gives its line, `next` and `stepIn` step, `disconnect` lets the game finish and exit cleanly (`tests/dap_session.rs`, Windows). |
| M9-TS-3400 | Integration | A stop in a debug build gives the function's named locals with type and value (number, string, boolean, a captured variable read through its cell) (`lang/debugger.rs`). |
| M9-TS-3401 | Integration | A stop lists the callers found on the stack: the stop's function and line, then its caller's (Windows). |
| M9-TS-3402 | Integration | Watch expressions at a stop read locals, fields (`p.x`), elements (`arr[1]`), `.length` and do arithmetic, comparison and string joins; errors name the problem (`lang/debugger.rs`). |
| M9-TS-3403 | Integration | Objects and arrays open into their fields and elements (`debug::variables`); a number has nothing inside. |
| M9-TS-3404 | Integration | A conditional breakpoint stops only when its condition is true (`i == 3` in a loop). |
| M9-TS-3405 | Integration | Hit conditions: a bare number is that hit only, `% 2` every second; the game runs to the end after the last stop. |
| M9-TS-3406 | Integration | A log point writes its message with `{expression}` values and does not stop the game. |
| M9-TS-3407 | Integration | A condition or hit condition that does not parse is reported and that breakpoint is not set. |
| M9-TS-3408 | Unit | Expression precedence, shadowing (the later declaration of a name wins), string and null rules (`debug_eval.rs`). |
| M9-TS-3409 | Unit | Bad expressions say what is wrong (ends too soon, unbalanced, unknown name, no field, no calls). |
| M9-TS-3410 | Unit | Hit conditions (`3`, `= 3`, `>= 3`, `> 3`, `< 3`, `% 2`) and log message interpolation. |
| M9-TS-3411 | Unit | Objects and arrays are read from memory by their layout: fields, `.length`, elements, out of range, children listings. |
| M9-TS-3412 | Integration | Break on throw: with it off a caught `throw` does not stop; on, the game stops at the `throw` statement (reason exception) with its locals readable, and runs on after `continue` (`lang/debugger.rs`). |

## M9 — One host: the renderer chosen from what the game uses

| ID | Kind | What |
|---|---|---|
| M9-HOST-01 | Unit | The tier of a set of engine names is the highest among them (`ui` < `world2d` < `world3d`); only names above `ui` are listed in `uses`, sorted and once (`platypus_core::renderer`). |
| M9-HOST-02 | Unit | A scene or prefab file names its component and asset types (`"type"` and `"$type"` at any depth). |
| M9-HOST-03 | Unit | Each tier parses back from its name (`ui`, `world2d`, `world3d`); anything else is none. |
| M9-HOST-04 | Unit | Every name of the tier table is a class or namespace of the real engine manifests (no stale tags). |
| M9-HOST-05 | Unit | Every class and namespace of `platypus_render_api` has a tier above `ui`, and so do `Camera` and `Gizmos`. |
| M9-HOST-06 | Unit | A compiled program that is only UI (React state, `Debug.log`, `Time`, `Vector3`) needs `ui` with nothing listed. |
| M9-HOST-07 | Unit | A program that adds a `Camera` needs `world2d` (`uses: ["Camera", "GameObject"]`); with a `MeshRenderer` too it needs `world3d`. |
| M9-HOST-08 | Unit | A program that adds a `TextMesh` needs `world2d`. |
| M9-HOST-09 | Unit | A `Camera` used only in a top-level function nothing calls does not count (the unused function is not compiled): `ui`. |
| M9-HOST-10 | Unit | With no renderer set, the host starts a `ui` program on GLES and a `world2d` / `world3d` one on wgpu with the world (`host::resolve`). |
| M9-HOST-11 | Unit | The command line's `--renderer` beats the project's `renderer`, which beats the tier (`vulkan`, `gles`, `cpu` each way). |
| M9-HOST-12 | Unit | A UI-only renderer (`gles`, `cpu`) for a program that uses the world warns naming the renderer, the names it uses and "3D Not Supported"; `vulkan`, or a `ui` program, does not. |
| M9-HOST-13 | Unit | Engine calls named only inside strings (the md-reader's bundled docs: `Model.load(..).whenLoaded()`, `Light.measureIlluminance`) pull no facade chunk in and do not count: `ui`. |
| M9-HOST-14 | Unit | `platypus-build package --renderer` writes `renderer` into the exe's embedded `project.json` over the project's (`auto` leaves it out, no argument keeps the project's), warns once for a UI-only renderer of a world bundle, and writes `THIRD-PARTY-NOTICES.md` beside the exe. |
| M9-HOST-15 | Unit | A scene or prefab file brings `GameObject` with its component types; a script component type (`Spinner`) has no tier of its own, `GameObject` makes it `world2d`. |
| M9-HOST-16 | Unit | A program with only a registered component (it logs in `onUpdate`, touches no object) needs `world2d` with `Component` in `uses`; so does a class that extends `Component` with no `register`. |
| M9-HOST-17 | Unit | A program that only creates a `GameObject` (and names it) needs `world2d` (`uses: ["GameObject"]`). |
| M9-HOST-18 | Unit | `extends Component`, `register({ .. })` and `new GameObject(..)` inside strings and comments do not count, nor does a plain object's `.children` (the scene hierarchy helper is not lowered): `ui`. |
| M9-TSC-01 | Unit | The default `tsconfig.json` is self-contained (no `extends`): ES2022, strict, `noUncheckedIndexedAccess`, `noImplicitOverride`, `isolatedModules`, `verbatimModuleSyntax`, `moduleResolution: bundler`, `jsx: react-jsx`, `paths` to `src/modules`, `include: ["src"]` and `files: ["types/platypus.d.ts"]`. |
| M9-TSC-02 | Unit | `init` writes that `tsconfig.json` (keeping an existing one) and `types/platypus.d.ts`, the text `platypus-build types` writes (it declares `Vector3` and `GameObject`), so an editor completes engine names at once. |
| M9-TSC-03 | Unit | `init --editor-files` rewrites only `tsconfig.json` and `types/platypus.d.ts` (a stale declarations file is replaced) of one game or of every game in a folder; the other files stay byte-identical; a folder without games is an error. |
| M3-INS-01 | Unit | `UiTree::inspect` reports a node's kind, classes, parent and border box; an unknown node is `None`. |
| M3-INS-02 | Unit | `inspect` lists the matching rules with selector text and marks which declarations win the cascade (specificity, order, inline, `!important`). |
| M3-INS-03 | Unit | `inspect_set_style` changes a node live and an empty value removes the inline declaration again. |
| M3-INS-04 | Unit | `Bundle::parse` reads `uiInspector` (false when absent): the host's fast path without `--add-ui-inspector`. |
| M3-INS-05 | Unit | `UiInspector` getters read the published snapshot (boxes, classes, children, inline styles, rules and declarations); an unknown or negative id answers 0 / `""` / `false`. |
| M3-INS-06 | Unit | The host learns what to publish (hovered, selected, expanded) and takes the queued style edits; with the inspector off the edits are dropped. |
| M3-INS-07 | Integration | Compiled TypeScript calls `UiInspector`: off, it answers nothing and drops the edit; on, it reads the published snapshot (kind, child, rule, declaration, inline) and queues `select` / `expand` / `setStyle`, in every GC mode. |
| M3-INS-08 | Integration | `platypus-build build --add-ui-inspector` appends the overlay to the program (it compiles) and writes `uiInspector` into the bundle; without the flag the bundle has neither. |
| M3-INS-09 | Unit | Pick mode: a press on the screen UI is swallowed with its release and its node comes back from `takeClick` once; not picking, or the inspector off, lets presses through. |
| M3-INS-10 | Integration | The editor built with `--add-ui-inspector` shows a "UI" tab with the editor's own UI tree (its `root` row) and takes F9 without a fault (windowless `--bench` run). |
| M3-INS-11 | Unit | The inspector value logic (`tools/platypus_build/inspector/values.ts`): numbers with units found (not inside colours or names) and stepped at the caret, colours read and written as hex / rgb / hsl and round-tripped through hsv, easing keywords and `cubic-bezier()` found in a transition and written back (as a keyword when it is one), gradients split into head and stops and formatted, autocomplete ordering. Run natively in every GC mode (`editor/test/ui-values.test.ts`). |
| M3-INS-12 | Unit | `inspect` gives the computed form of values with `calc()` (percentages against the parent's box), `var()` and relative units, and none for plain values. |
| M3-INS-13 | Unit | `inspect` reports the layout a flexbox preview draws: display, direction, wrap, justify, align, gaps. |
| M3-INS-14 | Unit | `inspect_set_class` adds and removes a class (once), and `inspect_class_names` lists the classes the stylesheets mention. |
| M3-INS-15 | Unit | `inspect_pseudo` lists the rules matching `::before`, `::after` and the other pseudo-elements, apart from the element's own rules. |
| M3-INS-16 | Unit | Forced states (`hover`, `active`, `focus`, `focus-visible`), class edits and the pseudo view reach the host; off, nothing is queued; `probe` keeps up to 256 nodes. |
| M3-INS-17 | Unit | The style table (properties, keywords, kinds, docs, units) and the stylesheets' class names answer autocomplete. |
| M3-INS-18 | Unit | `inspect_brief` has the boxes and names but none of the styles. |
| M3-INS-19 | Unit | `inspect` layout has margins and paddings in px (percentages of the parent's content width) for a box-model overlay. |
| M3-INS-20 | Unit | `inspect_rule_matches` names the elements a rule styles (a pseudo-element rule: its owners); unknown sheet or rule: none. |
| M3-INS-21 | Unit | Highlights (node or rule) and the box focus reach the host and the highlighted boxes come back. |
| M3-INS-22 | Unit | Text copied from the inspector (`UiInspector.copy`) waits for the host; dropped when the inspector is off. |

## Readiness port (text effects, 2D physics, colour space)

| ID | Kind | Checks |
|---|---|---|
| RDY-EVT-01 | Unit | `EventList` (no type arguments): listeners run in order; `addListener` returns a token and `removeListener(token)` removes that one; a throwing listener doesn't stop the rest; a listener may remove itself. |
| RDY-PHY-01 | Unit + integration | `Physics2D.ignoreCollision`: two ignored colliders pass through each other (rapier pair filter in `platypus_physics`; `set_ignored` in `platypus_physics_api`), also after one collider is rebuilt; `false` lifts it and the contact returns. |
| RDY-PHY-02 | Unit | `HingeJoint2D` (kind `hinge2d`) hinges about +z and connects `Rigidbody2D`s; a hung body swings when pushed. |
| RDY-PHY-04 | Unit | `Rigidbody2D.addForce(..., Impulse)` changes `velocity` at once (native reads rapier live), not after the next step. |
| RDY-PHY-05 | Unit + integration | A body without colliders gets rotational inertia from the box its object's scale stands for (`set_mass(id, mass, size)`), so a hinged chain pushed before the first step swings (also with limits of -45..225 degrees). |
| RDY-RND-01 | Unit | `colorSpace: "srgb"` in `project.json`: world colours (sprites, materials, lights, text meshes, lines, particles, the camera background) are converted from sRGB to linear on the way to the renderer; alpha is never converted. |
| RDY-RND-02 | Unit | `bleed_transparent`: fully transparent pixels take the average colour of their nearest visible neighbours (within the radius), alpha never changes, bad sizes are ignored; textures are bled on load and when cooked. |
| RDY-RND-03 | Headless render | `WorldQuad.flat` quads (2D sprites) write no depth, so sprites at one depth aren't cut by the rounding error in a tilt. |
| RDY-TEX-01 | Unit | `SpriteRenderer.drawMode`: `tiled` repeats the tile across `size` and cuts it off at the edge; `sliced` keeps the corners (from `Sprite.border`) and stretches the rest (`sprite_quads`). |
| RDY-TEX-02 | Integration | `Texture.load` returns the same texture for the same file and settings (a scene loaded again shares it). |
| RDY-INP-01 | Integration | `input.getAxis("Horizontal" / "Vertical")` eases keys like Unity's default axes (3 per second); `getAxisRaw` snaps; sticks aren't eased. |
| RDY-TXT-01 | Unit | `textEffect` names combine (`wavy rainbow`), `none` clears, an unknown name is refused, and only the always-on ones are ambient. |
| RDY-TXT-02 | Unit | Glyphs not yet reached by `textReveal` are invisible, a fresh one is part way through its entrance, and an old one has no effect left (a blink may be out for a moment). |
| RDY-TXT-03 | Unit | Always-on effects follow the clock and the glyph's index (wavy offsets differ over time and along the line; rainbow overrides the hue). |
| RDY-TXT-04 | Headless render | `textReveal: 4` draws only the first four glyphs, at the positions they have in the full text; `0` draws nothing. |
| RDY-TXT-05 | Unit | `UiTree::is_animating` is true only while text with an always-on effect is drawn (not for entrances like `drop`, nor plain text). |
| RDY-TXT-06 | Unit | Entrances keep their shapes: fade only fades; zoom-in grows from nothing, zoom-out shrinks from double; drop overshoots; pixar bounce arrives from the right and hops; blink is fully on or off, random per glyph while arriving, then lit with rare dips. |
| RDY-TXT-07 | Headless render | Glyphs age by real time (`UiRenderer::set_effect_time`) from when they were first drawn shown: settled glyphs match plain text when a fourth appears (still arriving), and after a pause with the reveal unchanged it has finished arriving. |

## web-ui facade (`web_ui`, `web_ui_c`, in the web-ui repo)

| ID | Kind | Checks |
|---|---|---|
| WUI-APP-01 | Unit | `web_ui::Program`: `createRoot().render(..)` mounts the screen's root, the draw list is not empty, and pointer clicks over a box run its `onClick` (twice: `clicks 2`); a click outside runs nothing. |
| WUI-APP-02 | Unit | Timers run from the frame clock: a `setTimeout(.., 100)` set in an effect has not fired at 50 ms and has at 150 ms. |
| WUI-APP-03 | Unit | winit pointer positions become logical pixels (divided by the scale factor), a wheel line is 40 pixels with the DOM's sign, and buttons get the DOM's numbers (right = 2). |
| WUI-APP-04 | Unit | Keys get DOM `key` / `code` names (`a` / `KeyA`, `Enter`, `" "` / `Space`); control characters type no text; repeats and releases carry over. |
| WUI-APP-05 | Unit | A plugin given as manifest JSON plus a registered (name, address) symbol is callable from the program (`Calc.twice(21)` shows 42). |
| WUI-APP-06 | Unit | A program that does not compile is an `Err` naming the unknown name, not a panic. |
| WUI-APP-07 | Unit | An entry file follows its relative imports and loads the stylesheet it imports (`.big` sizes the box to 123 x 45). |
| WUI-C-01 | Unit | `web_ui_register` refuses NULL, non-JSON, a manifest without a namespace and a count without symbols (-1); a good plugin returns 0, its symbols are found by name and its manifest is kept for `web_ui_start`. |
| WUI-C-02 | Unit | `web_ui_start` with NULL options, or options with neither an entry nor a source, returns exit code 1 without opening a window. |
| WUI-EX-01 | Manual | `cargo run -p hello-rust -- --screenshot out.png` and `cargo run -p hello-c -- --screenshot out.png` open a window, draw the app (the Rust plugin's greeting; the C plugin's counter) and write the picture. |
| WUI-APP-08 | Unit | `Source::Bundle`: a bundle built by `web_ui_build::build` starts with its sources deleted; its embedded CSS sizes the box (77 x 11) and assets resolve from the folder above `build/`. |
| WUI-APP-09 | Unit | Copy and paste in an `<input>` go through the program's clipboard (select all, copy, End, paste: `abcabc`), and `Program::ime_area` is `None` until a field has focus. |
| WUI-APP-10 | Unit | `Program::reload`: a program that doesn't compile is refused and the old one keeps running; a good one replaces it (the tree shows the new UI) and the old program's pending timer never fires into it. |
| WUI-APP-11 | Unit | The hot-reload watcher (`watch::Watch`) sees an edit under the watched paths once, and ignores `build/` (and `types/`, `plugins/`). |
| WUI-GFX-01 | Unit | `Renderer::parse` reads `gles` / `wgpu` / `vulkan` / `cpu` / `auto`; `Auto` tries GLES, then wgpu, then the CPU; a named renderer is the only try. |
| WUI-GFX-02 | Manual | `web-ui run app --renderer cpu` and `--renderer wgpu` (and `--screenshot out.png` with each) draw the app; with ANGLE's EGL made unavailable (`WEB_UI_ANGLE_DIR` at an empty folder, without `static-angle`) the default falls back to wgpu. |
| WUI-WIN-01 | Unit | Secondary windows in `web_ui::App` (web-ui `web_ui/src/window/windows.rs`): tool, dialog and popup windows are owned by their parent (the main window by default), skip the taskbar and have close only; a popup has no decorations and takes no focus; normal and borderless windows have no owner. |
| WUI-WIN-02 | Unit | A window with no position is centred on its parent, 24 px further for each later window of that parent, wrapping after eight (web-ui `web_ui/src/window/windows.rs`). |
| WUI-WIN-03 | Unit | A secondary window's screenshot is `<stem>-<slug of the title>.png`; empty titles are `window<handle>`, repeated ones get `-<handle>` (web-ui `web_ui/src/window/windows.rs`). |
| WUI-WIN-04 | Unit | `createRoot(win).render(..)` renders into the window's own tree once the host gave it a UI (`Program::open_window_ui`), a click through `window_input` reaches its handler and not the main tree's, and `close_window_ui` drops it (web-ui `web_ui/src/program.rs`). |
| WUI-WIN-05 | Unit | Input of a window that is the root of its own family (no parent) waits for its domain's turn in `Program::frame`, then runs its handler (web-ui `web_ui/src/program.rs`). |
| WUI-WIN-06 | Unit | A reload keeps an open window's UI; the new code claims the keyed window with `Window.create({ key })`, mounts its root again and the next frame renders it (web-ui `web_ui/src/program.rs`). |
| WUI-WIN-07 | Manual | `web-ui run` an app that calls `Window.create({ title, style: "tool" })` and `createRoot(win).render(..)`: a second OS window opens centred on the main one, draws its own UI, takes clicks and typing, `onClosed` / `onCloseRequested` run, closing the main window closes it, and `--screenshot out.png` also writes `out-<title>.png`. |
| WUI-LIC-01 | Unit | `web-ui package` writes `THIRD-PARTY-NOTICES.md` (the embedded text) beside the package; `--no-notices` leaves it out. |
| WUI-LIC-02 | Integration | `web_ui_notices`' `notices_are_current`: the committed `THIRD-PARTY-NOTICES.md` is what the generator writes now from web-ui's `Cargo.lock` (skipped where `cargo metadata --offline` can't run). |
| WUI-LIC-03 | Unit | `web_ui_notices`: SPDX expressions (copy of `M9-LIC-03`). |
| WUI-LIC-04 | Unit | `web_ui_notices`: licence files classified by name or text (copy of `M9-LIC-04`). |
| WUI-LIC-05 | Unit | `web_ui_notices`: copyright lines found (copy of `M9-LIC-05`). |
| WUI-LIC-06 | Unit | `web_ui_notices`: the `--check` comparison (copy of `M9-LIC-06`). |
| WUI-LIC-07 | Unit | `web_ui_notices`: the dependency tree from `cargo metadata` (copy of `M9-LIC-07`). |
| WUI-LIC-08 | Unit | `web_ui_notices`: a dual-licensed crate listed once (copy of `M9-LIC-08`). |
| WUI-LIC-09 | Unit | `web_ui_notices`: `AND` expressions (copy of `M9-LIC-09`). |
| WUI-LIC-10 | Unit | `web_ui_notices`: MPL-2.0 crates (copy of `M9-LIC-10`). |
| WUI-LIC-11 | Unit | `web_ui_notices`: unknown licences, copyleft and missing files fail unless allow-listed (copy of `M9-LIC-11`). |
| WUI-LIC-12 | Unit | `web_ui_notices`: identical licence texts printed once (copy of `M9-LIC-12`). |
| WUI-LIC-13 | Unit | `web_ui_notices`: NOTICE and reviewed bundled licence files (copy of `M9-LIC-13`). |
| WUI-TYPES-01 | Unit | The declarations of the web APIs and a plugin manifest name the plugin's namespace and function and the UI (`createRoot`); without the plugin there is no `Calc`. |
| WUI-TYPES-02 | Unit | `web-ui types` writes `types/web-ui.d.ts` and a `tsconfig.json` only when there is none; an existing tsconfig is left alone and the declarations are rewritten. |
| WUI-BLD-01 | Unit | `AppBundle::parse` reads `source`, `cssText`, `assets` and `title`, ignores keys it doesn't know (`renderer`), and refuses format 2, a missing `source` and non-JSON. |
| WUI-BLD-02 | Unit | `AppBundle::stylesheet`: `cssText` wins over the loose file (and counts as `<bundle>.css`); without it the loose `css` file, else `<bundle>.css`, is read; neither: none. |
| WUI-BLD-03 | Unit | `web_ui_build::build` follows the entry's imports, embeds its imported CSS as `cssText` (`@import`s first), and writes no `cssText` for a program without stylesheets. |
| WUI-BLD-04 | Unit | `platypus-build build` writes the bundled CSS into `game.pbundle` as `cssText` as well as `build/game.css`; `platypus-app` applies `cssText` and falls back to `game.css` for older bundles. |
| WUI-PKG-01 | Unit | `ts_build::pe::set_resources` (ts-native; re-exported as `web_ui_build::pe`) writes an `ExeInfo` (product, description, `<exe>.exe`, no `Comments` when `None`, version `0.4.1-beta` as 0.4.1.0) and a converted icon (seven sizes) into a PE file; `read_resources` reads them back. |
| WUI-PKG-02 | Unit | `web-ui` app folders: without `project.json` the name and title are the folder's, version 0.1.0, 800 x 600; the entry is `src/main.tsx`, then `src/main.ts`, `main.tsx`, `main.ts`; `main`, `width` / `height` (clamped to 1) are read; a missing `main` or broken JSON is an error. |
| WUI-PKG-03 | Unit | `web-ui build` writes `build/app.pbundle` with the project's title, the imported CSS as `cssText`, and the compiled source. |
| WUI-PKG-04 | Unit | `web-ui package` with a non-PE host: the host's old payload is dropped, the new one holds `build/app.pbundle`, `project.json` and `assets/**` in that order, the output is `build/<name>` (no `.exe`), and it unpacks into a folder whose project and bundle load. |
| WUI-PKG-05 | Unit | `web-ui package` on Windows: `build/<name>.exe` gets the project's product name, file name, version (1.2.0.0) and the `--icon` PNG as a seven-size icon, and still carries the payload. |
| WUI-PKG-06 | Unit | `web-ui` plugins: crates are the `src/plugins/*` folders with a `Cargo.toml` (in folder order, named by `[package] name`); the generated launcher is `<name>-launcher` with its own `[workspace]`, depends on `web_ui_cli` and every plugin by forward-slash paths, and its `main` passes each crate's `PLUGINS` to `web_ui_cli::main_with`. |
| WUI-EX-02 | Manual | `examples/notes-app`: `web-ui run` builds the launcher with the `notes` plugin and shows two notes (class), the note count (callback), the summary (promise) and a word count (value); a bare `import "plural"` resolves to `src/modules/plural.ts`. |
| WAPI-01 | Unit | `web_api::plugins()` with the default features holds the `localStorage` and `sessionStorage` namespaces. |
| WAPI-STO-01 | Unit | A storage area keeps items in first-set order (a re-set keeps its place), `key(n)` is null past the end, for negative and NaN; `getItem` of a missing key is null; `removeItem` and `clear` work. |
| WAPI-STO-02 | Unit | `localStorage` with a file: items (including astral characters) are read back by a new area in order, a removal is saved, and a damaged file starts empty. |
| WAPI-STO-03 | Unit | A write that would pass the 5 MiB quota (UTF-16 units of keys and values) is dropped; replacing an item counts its old size out first. |
| WAPI-STO-04 | Unit | The declarations: `declare namespace localStorage` / `sessionStorage`, `getItem(key: string): string \| null`, `setItem(key: string, value: string): void`, `length`. |
| WAPI-CLP-01 | Unit | The manifest declares `navigator.clipboard` (a `const clipboard: Clipboard` and `declare class Clipboard`) with `readText` and `writeText` marked `promise` (the compiler declares them `Promise<string>` / `Promise<void>`). |
| WAPI-CLP-02 | Unit (ignored: touches the real clipboard) | Text with an emoji round-trips through the OS clipboard; the text that was there is put back. |
| WUI-TS-01 | Unit | A class two manifests declare has the functions of both; a name both declare keeps the first manifest's (a plugin adds `grow` to `Node`, `focus` stays the UI's). |
| WAPI-FS-01 | Unit | `UiTree::set_fullscreen`: the element matches `:fullscreen`, is laid out over the whole window, paints above a `zIndex: 999` fixed box over a black `::backdrop`, takes hits, is no focus-trapping modal, and returns to its old rect and style after; the root and unknown nodes are refused. |
| WAPI-FS-02 | Unit | Fullscreen requests apply on the host's frame, not before: the promise resolves and `fullscreenchange` fires; a node the host can't show rejects; Esc (`exit_by_user`) fires a change; `exitFullscreen` with nothing fullscreen rejects; `fullscreenchange` goes to the `document` listeners of `web_ui_react`'s registry (a listener of another type is not called). |
| WAPI-FS-03 | Unit | The `document` manifest adds `requestFullscreen` (a promise) to `UiNode` and has a nullable `fullscreenElement` and the `exitFullscreen` promise. |
| WAPI-FS-06 | Unit | `document.removeEventListener("fullscreenchange", f)` (`web_ui_react::remove_listener`) removes the listener added with that function key; another type or another function removes nothing (web-ui `web_api_fullscreen`; the facade is `M3-EVT-14`). |
| WAPI-FS-07 | Unit | `toggle_by_user` (F11) shows the page fullscreen, a second press leaves, `fullscreenchange` fires for each, an empty page or a node the host refuses changes nothing (web-ui `web_api_fullscreen`). |
| WAPI-FS-05 | Unit | `project.json` `fullscreenKey` is off unless it is the boolean `true` (web-ui `web_ui_cli::project`). |
| WAPI-FS-04 | Manual | A scratch app asking for fullscreen at start: the window goes 1920 x 1080, the element fills it with its `:fullscreen` style, the promise resolves with `fullscreenElement` set, one `fullscreenchange`. |
| WUI-TS-02 | Unit | A plugin's TypeScript facade becomes declarations: `__xm_C_m<T>(self: C, ..)` a member of `C` (receiver dropped), `__xt_O_m` a static, `interface` / `type` kept as written, a `/** */` above as the doc; other functions are not declared. |
| WAPI-WRK-01 | Unit | The worker manifest has the `Worker` class with its constructor, the `self` namespace and the facade; the d.ts declares `MessageEvent<T>`, `postMessage<T>(message: T)` and the typed `addEventListener`, not the JSON natives. |
| WAPI-WRK-02 | Unit | Outside a worker `self.postMessage` does nothing and `self.addEventListener` gives no token; `pump` with no workers delivers nothing. |
| WAPI-WRK-03 | Unit | A compiled program starts a worker, posts it a typed object; the worker answers from its own `setTimeout` and the main listener reads the typed answer. |
| WAPI-WRK-04 | Unit | A worker's messages arrive in order; a worker that calls `self.close()` ends and is forgotten (`running()` is 0). |
| WAPI-WRK-05 | Unit | Workers that fail to compile or whose URL the host can't load end without messages. |
| WAPI-WRK-06 | Unit | `build` bundles every `new Worker("<literal>")` program and the workers they start into `workers` (by URL as written); a missing one is a warning. |
| WAPI-WRK-07 | Manual | `web-ui run examples/hello-app` (release): the worker counts the primes below 5,000,000 and the page shows 348513. |
| WAPI-WRK-08 | Unit | A `MessageChannel`'s ports pass messages in order, keep them until a listener exists, deliver nothing to the sender, forget a closed port (web-ui `web_api_worker/src/channels.rs`). |
| WAPI-WRK-09 | Unit | `BroadcastChannel`s of one name hear each other across threads, not themselves nor other names. |
| WAPI-WRK-10 | Unit | The manifest declares `MessagePort`, `MessageChannel` and `BroadcastChannel` with the typed `postMessage<T>`. |
| WUI-TS-03 | Unit | A facade's `__xp_O_p(): R` is declared as the read-only static `readonly p: R;` of `O`, and `__xg_C_p(self: C): R` as the read-only member property of `C`. |
| OS-PATH-01 | Unit | POSIX `path` rules as Node's: `join`, `normalize` (`..` past the root dropped), `resolve` (from the right, then the working folder), `dirname`, `basename` with an extension, `extname` (a leading dot is no extension), `relative`, `isAbsolute`. |
| OS-PATH-02 | Unit | Windows `path` rules: drives, both separators, `\\server\share` roots, another drive in `resolve`, `relative` without case and across drives. |
| OS-PATH-03 | Unit | A compiled program calls `path.join(...parts)` (rest), `path.basename(p, ext)` (optional), `resolve`, `relative` and `path.sep`. |
| OS-FS-01 | Unit | The `fs` and `process` d.ts declare the facades and leave out the `#[hidden]` natives (`takeError`, `envPairs`); the manifest JSON marks them hidden and carries the facade. |
| OS-FS-02 | Unit | A failed read leaves `ENOENT: no such file or directory, open '<path>'` for `fs.takeError()`, which clears it. |
| OS-FS-03 | Unit | A compiled program makes a temporary folder, writes / appends / reads text, stats a file, round-trips bytes as a `Uint8Array`, renames, copies, lists a folder (sorted, typed entries) and removes it recursively. |
| OS-FS-04 | Unit | A missing file and an existing folder throw `Error`s with Node's codes (`ENOENT`, `EEXIST`), caught by the program. |
| OS-FS-05 | Unit | The async file operations (`file_task`) give the sync calls' results and failure text, `remove` needs `recursive` for a full folder, an unknown kind is `EINVAL`. |
| OS-FS-06 | Unit | `fs.readTextFile` / `writeTextFile` / `appendTextFile` / `mkdir` / `copyFile` / `rename` / `remove` return promises that settle when tasks are pumped; a failure rejects with an `Error` carrying Node's code. |
| OS-PRC-01 | Unit | `process.env` (a `Record`) and `getEnv` see the environment (`null` for an unset name), `cwd` is absolute, `argv` and `pid` are there, `run` gives a child's status and output, and a missing program throws `ENOENT`. |
| WUI-TS-04 | Unit | A facade's plain or `async` top-level `function name(..)` is declared as a global `declare function`; `async function __xm_..` is a member; `__` functions are helpers. |
| WUI-TASK-01 | Unit | `ts_api::task::pending`: values completed on another thread wait until `pump()` on the script thread, then settle in order; `outstanding()` counts the waiting ones. |
| WUI-TASK-02 | Unit | A cancelled task or one whose `Completer` is dropped never settles and is forgotten. |
| WUI-TASK-03 | Unit | `ts_api::task::feed`: every value a `Feed` (and its clones) sends arrives in order; the stream is forgotten when the last clone goes. |
| WUI-TASK-04 | Unit | `ts_api::spawn::run`: pool work resolves, rejects with the error's text, and a panic rejects as "task panicked: ..."; the callbacks run on the calling script thread, the work off it. |
| WUI-TASK-05 | Unit | 200 concurrent tasks all settle and the pool stays at 8 threads or fewer. |
| WUI-TASK-06 | Unit | `Task::abort(reason)` rejects once (a second abort does nothing), the work sees its `Cancel` flag, and its late result is dropped. |
| WUI-TASK-07 | Unit | `spawn::stream`: 1000 back-to-back values sent from another thread arrive in order on the pump, then the `end` listeners run once every sender is dropped; nothing is delivered before the pump. |
| WUI-TASK-08 | Unit | A stream closed by the script (`Stream::close`) makes `Sender::send` return false and drops what was queued; a pull queue (`on_ready`, `take`) hands values over in order. |
| WUI-TASK-09 | Unit | A result that arrives after its task was forgotten is dropped quietly; another script thread's tasks never settle on this thread. |
| WUI-TASK-10 | Unit | `spawn::run_async` (feature `async`): a future on the shared runtime settles on the script thread, can be aborted, and a panic in it rejects. |
| WUI-TASK-11 | Unit | `#[task]` writes a promise native: `Ok` resolves (`Callback<(T,)>`, or `Callback<()>` for `()`), `Err` rejects with its text; `&str` and `&[T]` parameters are copied for the body; works on a class method. |
| WUI-TASK-12 | Unit | A `#[task]` function is declared `promise: true` in the manifest (three of three). |
| NET-POL-01 | Unit | Schemes and the host list follow the policy (`*.domain` matches names under it, never the domain itself; case and a trailing dot ignored). |
| NET-POL-02 | Unit | Only public addresses pass when private ones are blocked (loopback, RFC 1918, link-local, CGNAT, multicast, broadcast, unique-local, IPv4-mapped forms); any private address in a name's answers refuses it. |
| NET-POL-03 | Unit | Framing headers (`Host`, `Content-Length`, ..) are forbidden and others (`Authorization`, `Cookie`) are not. |
| NET-POL-04 | Unit | A strict policy refuses `http:`, unlisted hosts and private IP literals before sending, and a listed name that resolves to loopback when it resolves; the default is open. |
| NET-FET-01 | Unit | A compiled program fetches from a local server: status / ok / statusText, headers, text once (`bodyUsed`, a second read rejects), `json<T>()`, POST with headers and a body, a 404 resolving, a followed redirect (`redirected`) and `redirect: "manual"` (the 302). |
| NET-FET-02 | Unit | `fetch` rejects a bad URL and another scheme with `TypeError: fetch failed`; `AbortController.abort()` rejects with `AbortError` and sets `signal.aborted`; `AbortSignal.timeout(50)` rejects with `TimeoutError`. |
| NET-FET-03 | Unit | Bodies are bytes: a response of all 256 byte values reads back through `bytes()`, `arrayBuffer()` and `blob()` (size and `Content-Type`), and a POST body given as `Uint8Array`, `ArrayBuffer`, `Blob` and a string with a non-ASCII letter is echoed back unchanged (`web_api_net` `tests/bodies`). |
| NET-FET-04 | Unit | `res.body` gives chunks as they arrive: the server sends one chunk and holds the rest until the program releases it, so the first `read()` resolves while the response is unfinished (`bodyUsed` true, `locked`); the remaining reads give the rest in several chunks, then `done`. |
| NET-FET-05 | Unit | `reader.cancel()` mid-stream: later reads are `done`, `text()` then rejects (the body is used), and the server sees its connection close. |
| NET-FET-06 | Unit | Aborting the request's `AbortSignal` while a body is read rejects the next read with `AbortError` and the server sees the connection close. |
| NET-FET-07 | Unit | A body stream shares one lock across `res.body` reads (a second `getReader()` throws `TypeError`), a read uses the body up (`text()` and `clone()` then reject), `releaseLock()` unlocks, and a `clone()` made before reading gives both copies every chunk. |
| NET-FET-08 | Unit | A 5 MB response through `bytes()` arrives whole and byte-exact; the test prints its time (about 60 to 130 ms in a debug build, 340 to 400 ms when each byte crossed as an `f64`). |
| NET-FET-09 | Unit | A 5 MB chunked response read through `res.body` arrives byte-exact in many chunks, and the running sum of the chunk lengths gives download progress (a mark per MiB). |
| NET-FET-10 | Unit | The generated declarations have `body?: string \| Uint8Array \| ArrayBuffer \| Blob`, `readonly body: ReadableStream<Uint8Array> \| null`, `arrayBuffer()`, `blob()`, `bytes()`, the `ReadableStream` / reader / `UnderlyingSource` types, and no hidden natives. |
| NET-BODY-01 | Unit | The network task gets one credit back per chunk the script takes (a window of 32 chunks read ahead); reading a body whole returns the queued chunks' credits at once and each later chunk's on arrival. |
| NET-BODY-02 | Unit | A clone gets every chunk, including those before it was made, and shares the transfer: it stops only when both bodies are cancelled; a used body cannot be cloned. |
| NET-BODY-03 | Unit | A failed body rejects a waiting read with its reason; a whole body cannot be taken while it is still arriving, nor twice, nor while a stream reads it. |
| NET-HDR-01 | Unit | `Headers` joins a name's values with `", "`, ignores case, gives `null` for a missing name and iterates sorted lower-case names (`keys`, `forEach`). |
| NET-WS-01 | Unit | A compiled program opens a WebSocket to a local echo server: `send` while connecting throws `InvalidStateError`, `open` (readyState `OPEN`), a text and a binary echo, `close(1000)` ends clean with readyState 3. |
| NET-WS-02 | Unit | A WebSocket to a bad URL reports `error` then `close` 1006 (not clean) after the program's listeners are added; `close(1001)` throws `InvalidAccessError`. |
| WAPI-VIB-01 | Unit | A vibration pattern is read as browsers read it: floored, clamped to 0..10000 ms (not a number is 0), at most 100 entries, a trailing pause dropped, empty when nothing vibrates; its vibrating spans and total. |
| WAPI-VIB-02 | Unit | The `navigator` manifest declares `vibrate` and carries the facade that takes `number | number[]`. |
| WAPI-VIB-03 | Unit | A compiled program calls `navigator.vibrate(200)` (returns `true`), a list, and `0` (stops); the plugin takes `[200]`, `[100, 50, 100]` and `[]`. |
| WAPI-VIB-04 | Manual | `navigator.vibrate([300, 200, 300])` with a gamepad that has force feedback connected: it rumbles twice. |
| WAPI-GEO-01 | Unit | A position or error becomes the facade's JSON (`NaN` and missing values are `null`, quotes escaped); `PositionOptions` are read (a negative timeout is none, `maximumAge` 0 asks fresh). |
| WAPI-GEO-02 | Unit | With a fake locator, a compiled program gets a typed `GeolocationPosition` from `getCurrentPosition`, a `GeolocationPositionError` (code 3) through the optional `error` callback, and two changing positions from `watchPosition` until `clearWatch`. |
| WAPI-GEO-03 | Manual | On Windows with location on for desktop apps, `getCurrentPosition` gives this machine's rough position; with it off, `error` gets code 1. |
| WAPI-SER-01 | Unit | `Settings::from_options` checks `baudRate`, `dataBits`, `stopBits` and `parity` as node-serialport does (messages name the option). |
| WAPI-SER-02 | Unit | The port list is JSON with `null` for what the system doesn't say. |
| WAPI-SER-03 | Unit | Settings map to a Windows DCB (byte size, parity, stop bits, the packed flags with DTR / RTS enable or the RTS handshake and CTS flow) and `COMMTIMEOUTS` (`[MAXDWORD, MAXDWORD, 50, 0, 0]`); `COM12` gets the `\\.\` prefix. |
| WAPI-SER-04 | Unit | Windows identifiers from recorded data: USB vendor / product ids from hardware ids (`USB\VID_2341&PID_0043`, `FTDIBUS\VID_0403+PID_6001+..`), serial numbers from instance ids (made-up ids refused), `COMn` from a friendly name, ports sorted `COM2` before `COM10`. |
| WAPI-SER-05 | Unit | Linux ports from a fake sysfs tree: ports with a `device`, `ttyS*` only with a driver, USB facts (ids, serial, manufacturer, location) from the folder above. |
| WAPI-SER-06 | Unit | macOS ports are the `cu.*` devices of a `/dev`-like folder. |
| WAPI-SER-07 | Unit | `SerialPort.list()` is a promise (task pool) of typed, sorted `PortInfo` (missing fields `undefined`), in three GC modes. |
| WAPI-SER-08 | Unit | Over a fake port: a compiled program opens, writes text and bytes, drains, receives `data` events (`Uint8Array`), closes; the `open` / `data` / `close` events and callbacks come in node's order; `path`, `baudRate`, `isOpen`; three GC modes. |
| WAPI-SER-09 | Unit | Failures: a callback gets the error (`Opening COM404: File not found`, `Port is not open`, `Port is already open`, refused options, a busy port), or an `error` event when no callback was given. |
| WAPI-SER-10 | Unit | `set` (defaults dtr and rts true, brk false), `update({ baudRate })`, `flush`, `get` run in order on the writer thread; the device sees the lines, settings and purge. |
| WAPI-SER-11 | Unit | An unplugged port reports `error` then `close`, `isOpen` is false, a later write fails with `Port is not open`. |
| WAPI-SER-12 | Unit | 20000 bytes in 200 chunks arrive in order; after `close()` finishes nothing more is delivered (a stream closed by script). |
| WAPI-SER-13 | Unit | A port and listener reachable only from Rust (after a collection, in all GC modes) still get their `data` event. |
| WAPI-SER-14 | Unit | An echoing port returns every write, text and bytes, in order. |
| WAPI-SER-15 | Unit | Real ports: on Linux and macOS a pty pair (`openpty`) loops back both ways through termios (read, write, drain, `update`, hang-up seen as an error); on Windows two ports named in `WEB_UI_SERIAL_TEST_PORTS=COM5,COM6` (com0com or two wired adapters) exchange 256 bytes each way, a locked port refuses a second open, closed ports reopen; skips when the variable is unset. |
| WAPI-SER-16 | Unit | The system's own port list reads without failing (prints it). |
| WAPI-SER-17 | Manual | `examples/serial-monitor` (`web-ui run`) lists a real device's port, opens it, prints its lines and sends text back. |
| WAPI-AUD-01 | Unit | `AudioParam` automation follows the spec's curves: the value before any event, `setValueAtTime` jumps, linear and exponential ramps from the event before, `setTargetAtTime` at one time constant (1/e of the way left), clamping to the nominal range, pruning past events without changing later values, `cancelScheduledValues`. |
| WAPI-AUD-02 | Unit | Biquad coefficients are the spec's (lowpass passes 10 Hz, cuts 10 kHz, gain Q dB at the corner; peaking +6 dB at its centre); oscillator shapes start as the web's; a sine on FFT bin 8 peaks there; decibels scale to bytes. |
| WAPI-AUD-03 | Unit | An oscillator through a gain plays only between `start` and `stop` (sample-exact), up-mixes mono to both channels and calls its `ended` listener once; a buffer source plays a slower buffer interpolated at its own rate and ends at its last frame. |
| WAPI-AUD-04 | Unit | A 500 Hz lowpass silences a 10 kHz tone; a panner at -1 sends mono all left; a 10 ms delay moves an impulse 10 frames; an analyser connected nowhere still hears its input (1500 Hz is bin 64); a cycle renders without hanging. |
| WAPI-AUD-05 | Unit | A 16-bit stereo WAV decodes to its samples; a 8 kHz file resamples to 16 kHz (twice the frames); data that isn't audio rejects with `EncodingError`. |
| WAPI-AUD-06 | Unit | A compiled program renders an `OfflineAudioContext` (square oscillator, `GainNode` automation, chained `connect`): state, rate, length and `type` read back, `ended` fires, the buffer holds the tone at 0.5 for 50 ms and silence after, and the context is `closed`. |
| WAPI-AUD-07 | Unit | A compiled program decodes a WAV from a `Uint8Array` (resampled to 48 kHz), plays a `createBuffer` filled with `copyToChannel` through a panner at 1 (all right), reads an analyser's `getByteFrequencyData` / `getFloatTimeDomainData` into typed arrays (1875 Hz is bin 10 of 128), and catches bad data's `EncodingError`. |
| WAPI-AUD-08 | Unit | A real-time `AudioContext` (the default device, or the timer thread without one) is `running`, its `currentTime` advances, `suspend()` and `close()` resolve and change `state`, and `resume()` after `close()` rejects with `InvalidStateError`. |
| WAPI-AUD-09 | Manual | `new AudioContext()` with an oscillator on the destination plays an audible tone on the default device; `suspend()` silences it. |
| WAPI-AUD-10 | Unit | A constant source outputs its offset between start and stop; the wave shaper's table is read linearly with clamped ends; the compression curve (hard and soft knee) and a compressor turning a loud tone down but not a quiet one. |
| WAPI-AUD-11 | Unit | A program makes a constant source, wave shaper (`curve` as `Float32Array`, `oversample`) and compressor, reads their parameters and renders. |
| WAPI-IDB-01 | Unit | IndexedDB keys sort as the spec says (numbers, then strings by UTF-16 code units, then arrays element by element); `null` and booleans are not keys; key paths read dotted fields, `length` and arrays of paths; a generated key is written at its path; key ranges parse and hold their bounds. |
| WAPI-IDB-02 | Unit | An object store with an in-line key path and a key generator numbers new records from 1 and after an explicit 10, refuses an out-of-line key, fails `add` of an existing key and a unique index clash with `ConstraintError` (the generator unchanged); multi-entry indexes hold each array element; undoing a put restores the record and its index entries; deleting a range keeps the indexes in step. |
| WAPI-IDB-03 | Unit | Index cursor steps follow `next`, `nextunique`, `prev` and `prevunique` (each key's lowest primary key); a store cursor walks a range backwards; crossed bounds are an empty range. |
| WAPI-IDB-04 | Unit | A database (version, stores, generator, records, indexes) survives its JSON file form; database names map to file names and back (`^` for capitals, `%XX` for other bytes) without case collisions. |
| WAPI-IDB-05 | Unit | A compiled program opens a database at version 2: `onupgradeneeded` (old 0, new 2) creates a store and an index and seeds it, then `onsuccess`; `add` / `put` / `get` / `count` / index `getAll` / `getAllKeys` fire in order, `complete` follows, a read-only `put` throws `ReadOnlyError`, an unknown store `NotFoundError`, opening at version 1 fails with `VersionError`, and the database is saved to its file. |
| WAPI-IDB-06 | Unit | A compiled program walks a store cursor over `IDBKeyRange.bound(2, 4)` updating and deleting records, an index cursor `prevunique`, and a key cursor with `advance(2)`, interleaved in request order; the changes are committed; `indexedDB.cmp` orders keys; a crossed `bound` throws `DataError`. |
| WAPI-IDB-07 | Unit | A unique-index clash fails its request with `ConstraintError`; the later request fails with `AbortError`; the transaction fires `error` then `abort` (its `error` the `ConstraintError`) and rolls back; a request on it then throws `TransactionInactiveError`; `abort()` undoes a put. |
| WAPI-IDB-08 | Unit | `indexedDB.databases()` lists a database and its version; `deleteDatabase` removes it and its file; opening it again upgrades from 0 and saves it anew. |
| WAPI-IDB-09 | Unit | The declarations are the web's: `indexedDB` and `IDBKeyRange` namespaces (their facade statics), `IDBObjectStore` / `IDBIndex` classes with generic `get<T>` / `put<T>` returning `IDBRequest<..>`, no hidden natives. |
| WAPI-SW-01 | Unit | The caches keep responses by URL: a later `put` replaces an earlier one at the end of the order, `find` without a name searches every cache, entries and caches are removed; everything reads back from `<dir>/caches.json`, `c_<name>/index.json` and the body files; cache names differing only in case get different folders. |
| WAPI-SW-02 | Unit | A compiled program opens a cache, `add`s a URL (one server hit), `match`es it twice (a fresh body each time) and misses another, `put`s a `new Response("made here", { status: 201 })` found by `caches.match`, caches `r.clone()` and still reads `r`, gets `TypeError` putting a read response and `add`ing a 404, and lists, deletes and checks caches and keys. |
| WAPI-SW-03 | Unit | `navigator.serviceWorker.register("sw.ts")` resolves after the service worker's `install` cached two URLs through `waitUntil`; the app's fetches then come from its cache (no new server hit), from a made `Response` (`respondWith`, the request's method seen), or the network (no `respondWith`); registering it again resolves, another URL is refused, `unregister()` stops it (fetches reach the server again), and a missing script rejects. |
| WAPI-SW-04 | Unit | The declarations: `caches` and `Cache` with promise members, `register`, the global `addEventListener(type, (e: FetchEvent) => void)`, `FetchEvent`; no hidden natives. |
| WAPI-SW-05 | Unit | `web-ui build` bundles the program a `navigator.serviceWorker.register("<literal>")` names with the workers (web-ui `web_ui_build`). |
| WAPI-SW-06 | Unit | Service worker scopes match by prefix (`/`, a path, an absolute URL) and the longest wins (web-ui `web_api_service_worker/src/sw.rs`). |
| WAPI-RTC-01 | Unit | Two `RTCPeerConnection`s in one compiled program connect over loopback: offer and answer (types, `v=0` SDP, signaling states, descriptions), trickled candidates held until the remote description is set; a send before `open` throws `InvalidStateError`; the answerer gets `datachannel` (label, ordered) and echoes a text and a binary message; both reach `connected`; closing the channel fires `close` and closing the connections leaves them `closed`. |
| WAPI-RTC-02 | Unit | The declarations: `RTCPeerConnection` with promise members, `createDataChannel(label, options?)`, `send(data: string \| Uint8Array)`, the `RTCIceServer` record; no hidden natives. |
| WAPI-CAN-01 | Unit | A compiled program fills on an `OffscreenCanvas`: `getContext("2d")` (null for other kinds, `canvas` back), `fillStyle` set and read back as the web writes colours, `save` / `restore` / `translate`, half-transparent fills read back unpremultiplied, invalid colours / alpha / line widths ignored, `setTransform` / `getTransform`, `clearRect`, and a resize clearing the canvas. |
| WAPI-CAN-02 | Unit | Paths: a filled `arc` circle and `isPointInPath`, a negative radius throwing `IndexSizeError`, a 4-wide stroke under `scale(2, 2)` 8 pixels thick, `setLineDash` dashes, even-odd vs non-zero fills, a `clip` kept until `restore`, `roundRect` corners, quadratic and cubic curves. |
| WAPI-CAN-03 | Unit | Linear and radial gradients through `fillStyle` (read back as a gradient), `addColorStop` outside 0..1 throwing, `destination-out` erasing and unknown operations ignored, `drawImage` of a canvas scaled without smoothing and from a source rect, `putImageData` / `getImageData` round trips (premultiplied precision), transparent black outside the canvas. |
| WAPI-CAN-04 | Unit | The declarations: `OffscreenCanvas`, `getContext(kind): CanvasRenderingContext2D \| null`, a writable `fillStyle: string \| CanvasGradient` from the facade setter, `getImageData(..): ImageData`, the `OffscreenCanvasRenderingContext2D` alias; no hidden natives. |
| WAPI-CAN-05 | Unit | A `<canvas>` element is 300 x 150 by default and its `width` / `height` attributes size it (relaid out when they change, nothing to load); it draws as an image of `canvas:<node id>` (web-ui `web_ui_dom/tests/image.rs`). |
| WAPI-CAN-06 | Unit | The UI image cache uploads a live image (`web_ui_core::live`) when first published and again only when republished, at the new size, and drops its texture when it is removed (web-ui `web_ui_render`). |
| WAPI-CAN-07 | Unit | `UiNode.getContext("2d")` on a `<canvas>` element: drawing before the first frame is kept when `sync` gives it the element's size and is published; nothing drawn, nothing republished; a later size change clears it; the element going drops its image. |
| WAPI-CAN-08 | Unit | Canvas text: `font` defaults to `10px sans-serif`, takes the CSS shorthand and ignores bad values (as do `textAlign` / `textBaseline`), is kept by `save` / `restore`; `measureText` widths, ink and font boxes, empty text 0 wide, spaces kept, tabs as spaces, centring; `fillText` ink sits on the baseline (or below `top`), `maxWidth` squeezes it (0 draws nothing); `strokeText` outlines. |
| WAPI-WASM-01 | Unit | A module assembled byte by byte validates, compiles and lists its exports; an exported `add` wraps on overflow; wrong arguments or an unknown export are `TypeError`s; an ill-typed body is a `CompileError` (web-ui `web_api_wasm/tests/main.rs`). |
| WAPI-WASM-02 | Unit | Recursive calls (`fac`), loops with `br_if`, `br_table` with a default, `if` / `else` with a result, and a function with two results. |
| WAPI-WASM-03 | Unit | Memory: data segments, little-endian stores, sign-extending loads, the last word in bounds and one byte past it trapping, `memory.grow` / `size` up to the maximum; an exported mutable global read, set and type-checked. |
| WAPI-WASM-04 | Unit | Traps (divide by zero, signed overflow, `unreachable`, NaN and out-of-range conversions, endless recursion, `call_indirect` type mismatch, null and out-of-table entries) are `RuntimeError`s with the spec's messages; a signed remainder by -1 is 0; saturating conversions don't trap; the instance works afterwards. |
| WAPI-WASM-05 | Unit | Imported host functions get their arguments, read memory through the caller and return results; a host error traps with its message; imported globals; missing or mismatched imports are `LinkError`s. |
| WAPI-WASM-06 | Unit | Float `min` / `max` (NaN, signed zeros), `copysign`, `nearest` (ties to even), `sqrt`, f32 adds; `popcnt`, `clz`, `extend8_s`, rotations mod 32. |
| WAPI-WASM-07 | Unit | A start function runs at instantiation; a data segment out of bounds or a trapping start function fails instantiation as a `RuntimeError`. |
| WAPI-WASM-08 | Unit | Compiled TypeScript (normal, GC-stress and GC-off runs agree; WAPI-WASM-08..18 alike, web-ui `web_api_wasm/tests/ts/mod.rs`): `WebAssembly.validate`; `new WebAssembly.Module` of bad bytes, empty bytes, SIMD and an imported memory throws `CompileError` (`instanceof` it and `Error`, `name`, message). |
| WAPI-WASM-09 | Unit | `WebAssembly.Module.imports` / `exports` give `{ module, name, kind }` / `{ name, kind }` in order. |
| WAPI-WASM-10 | Unit | Exported functions: ToInt32 wrapping and truncation, strings / booleans / null / missing arguments, f64, f32 rounding, i64 as `bigint` (wrapping, `TypeError` for a number), no result is `undefined`, several an array, 8 parameters, extra arguments ignored, `typeof` / `in` on `exports`. |
| WAPI-WASM-11 | Unit | Traps are `WebAssembly.RuntimeError`s with the spec's messages (divide by zero, overflow, unreachable, out of bounds, call stack exhausted), `name` and `String(e)`; the instance works after. |
| WAPI-WASM-12 | Unit | Imports: functions with arguments and results, i64 (`bigint`) both ways, an f64 import, an import calling back into an export, an imported `Global`, an import's exception (an `Error` or a string) comes through unchanged, the instance works after. |
| WAPI-WASM-13 | Unit | Linking: no import object or module is a `TypeError`; a missing field, a number for a function, a function for a global, a number or immutable `Global` for a mutable global is a `LinkError`; a matching `Global` for an immutable one links; a start function runs, its import's exception and its trap come through. |
| WAPI-WASM-14 | Unit | `Memory.buffer` is a live view (`Uint8Array` and `DataView` writes seen by wasm and back), the same object until `grow`; `grow` from script and from wasm, past the maximum a `RangeError` / -1; the grown memory keeps its bytes; a standalone `new WebAssembly.Memory`. |
| WAPI-WASM-15 | Unit | Exported globals read and write (ToInt32, an immutable one throws `TypeError`, i64 as `bigint`); `new WebAssembly.Global` of i32 / f32 / i64 with defaults and wrapping, a bad type a `TypeError`. |
| WAPI-WASM-16 | Unit | `compile` and `instantiate` (from bytes: `{ module, instance }`; from a module: the instance) resolve, and reject with `CompileError` / `TypeError` / `RuntimeError`; `await` with a destructured result and `try` / `catch`; settled after the synchronous code. |
| WAPI-WASM-17 | Unit | Import closures and export closures kept only through `instance.exports` and the import object survive collections (stress mode collects at every allocation); 20000 calls each way and 2000 i64 calls keep their checksums. |
| WAPI-WASM-18 | Unit | 10^5 calls each way (script to wasm to script) keep their checksum and the live heap does not grow with the number of calls; 5000 more in GC-stress mode agree. |
| WAPI-WASM-19 | Unit | The generated declarations: `declare namespace WebAssembly` with `validate`, `compile`, both `instantiate` overloads and the class and type aliases (`const Module: typeof WasmModule`); the facade classes declared without bodies; hidden natives and helpers not declared. |
| WAPI-WASM-20 | Unit | The plugin's natives from Rust: module import / export descriptions, instantiation with a dispatcher (`Callback::from_fn`), argument slots (i64 halves, ToInt32), `import_fail` and an unanswered import trap, globals (wrapping, immutable `TypeError`), memory growth, unknown ids and bad bytes (web-ui `web_api_wasm/tests/main.rs`). |
| WAPI-FFV-01 | Unit | The built `ffvpx` shared library (Firefox's ffvpx, `FFVPX_SRC`) exports every name `web_api_media`'s loader needs, over 400 exports in all, and reports avcodec 63 / avutil 61 (web-ui `ffvpx/tests/library.rs`; every `WAPI-FFV` test skips without `FFVPX_SRC`). |
| WAPI-FFV-02 | Unit | The decoders in the library: VP8, VP9, MP3, FLAC and the PCM formats; AV1, Opus, Vorbis, H.264 and AAC are not (they need dav1d / libopus / libvorbis, or are patent-encumbered). |
| WAPI-FFV-03 | Unit | The library loaded at run time decodes a hand-built FLAC frame (STREAMINFO extradata, 16 mono samples stored verbatim, both CRCs) back to the exact samples (`ffvpx/tests/decode.rs`). |
| WAPI-FFV-04 | Unit | It decodes a hand-built MPEG-1 Layer III frame (44.1 kHz, 417 bytes, one coded spectral line) to 1152 samples that are not silence. |
| WAPI-FFV-05 | Unit | It decodes a hand-built VP8 key frame (boolean-coded header written by a test encoder, one skipped DC-predicted macroblock) to a 16 x 16 yuv420p picture, every sample 128. |
| WAPI-FFV-06 | Unit | A truncated or corrupt VP8 frame is an error from `avcodec_send_packet`, not a crash, and the decoder still decodes a good frame afterwards. |
| WUI-NASM-01 | Unit | The NASM the `nasm` crate builds from source (`NASM_SRC`, NASM 2.16.03, clang-cl + `link.exe`) runs and `nasm -v` reports 2.16.03 (web-ui `nasm/tests/main.rs`; the `WUI-NASM` tests skip without `NASM_SRC`). |
| WUI-NASM-02 | Unit | A tiny `.asm` (`mov eax, 42 / ret`) assembled with `-f win64` is a COFF object: AMD64 machine field, a `.text` section, the symbol `answer`, the bytes `B8 2A 00 00 00 C3`. |
| WUI-NASM-03 | Unit | That object linked into a DLL with `link.exe` and loaded: calling `answer()` returns 42. |
| WUI-NASM-04 | Unit | `ffvpx` built with NASM (the default on x86-64 when the `nasm` crate built one) reports the CPU extensions it can dispatch to (`av_get_cpu_flags`, printed with the levels tested) and has at least SSE2; skips without assembly (web-ui `ffvpx/tests/asm.rs`, which compares against `ffvpx_c.dll`, the same sources built without assembly). |
| WUI-NASM-05 | Unit | FLAC and MP3 frames decode to identical bytes in the assembly build at every CPU level (none, SSE2, SSSE3, SSE4, AVX, AVX2, all detected: `av_force_cpu_flags`) and in the C build. |
| WUI-NASM-06 | Unit | VP8 streams (hand-written valid headers, sparse pseudo-random entropy data, versions 0 to 3: six-tap and bilinear motion compensation, normal and simple loop filter; one key frame and three inter frames of 176 x 144) decode bit-identically in the C build and the assembly build at every CPU level; the output is not flat. |
| WUI-NASM-07 | Unit | The same for VP9 profile 0 streams (valid uncompressed header written by a test bit writer, random compressed header and tile data, switchable filters, compound prediction on odd seeds; 128 x 96 and 200 x 120). |
| WUI-NASM-08 | Unit | Informational: decoding 20 x 6 frames of 640 x 360 VP8 and VP9 in the C and the assembly build prints both times and the ratio (about 2x on the development machine); nothing is asserted about speed. |
| WUI-TS-06 | Unit | A facade's top-level `class` is declared as `declare class` without bodies, initialisers, private methods or `__` helpers (private fields stay as `private x;`); `__xt_O_m$Class` is one more overload of `m` (web-ui `web_ui_ts/src/facade_decls.rs`). |
| WUI-TS-07 | Unit | A facade whose first line is `// facade-when: A B` is appended only to a program whose code (not strings or comments) names one of the words; dotted aliases (`Kit.Gadget`) rename in the program (web-ui `web_ui_ts/src/lower/facade.rs`). |
| WAPI-CAN-09 | Unit | A texture drawn by another renderer on the device, handed in with `UiRenderer::set_external_image` under a `<canvas>` element's key, fills the element's box; removed, nothing is drawn (web-ui `web_ui_render/tests/ui.rs`). |
| WUI-LIVE-01 | Unit | Publishing a live image bumps its version; a wrong pixel count is ignored; removed images are gone (web-ui `web_ui_core::live`). |
| WUI-LIVE-02 | Unit | A video picture published as planes (`publish_yuv`) has no RGBA pixels and keeps its planes; an RGBA publish after it replaces them; planes too short for the picture are ignored. |
| WUI-TS-05 | Unit | A facade's `__xs_C_p` setter makes its property writable in the declarations (`p: T`, also with no getter), with its doc (web-ui `web_ui_ts/src/facade_decls.rs`). |
| WAPI-MED-01 | Unit | MIME types split into type and `codecs=` list; `Support` answers as browsers' `canPlayType` strings (web-ui `web_api_media/src/decode.rs`). |
| WAPI-MED-02 | Unit | The FFmpeg backend hands 4:2:0 frames over as planes (padded rows copied tight) with the stream's matrix and range from `AVColorSpace` / `AVColorRange` (`yuvj420p` is full range by its name), which convert to red; formats it can't take as planes are converted another way (`web_api_media/src/ffmpeg_frame.rs`). |
| WAPI-MED-03 | Unit | FFmpeg library file names carry the majors and a missing library is `None`; the loader's symbol lists are declared. |
| WAPI-MED-04 | Unit | `new Audio(wav)`: `loadedmetadata`, `duration`, `play()` resolves, `play` / `playing` / `pause` / `ended` events, `ended` and `paused`, `currentTime` at the end, seeking, `volume` clamped, `src = ""` (Media Foundation; skipped with no backend). |
| WAPI-MED-05 | Unit | A missing file: `play()` rejects and `error` fires with a message. |
| WAPI-MED-06 | Unit | `canPlayType` answers from the backend: WAV `maybe`, unknown types empty; with Media Foundation H.264 and AAC `probably`, an unknown codec empty. |
| WAPI-MED-07 | Unit | A `<video>` element (H.264 + AAC MP4 written at test time by the sink writer): the first frame shows before playing, top red and bottom blue (not upside down), `videoWidth` / `videoHeight` / `duration`, natural size and 4:3 shape reach layout, frames advance while playing, `ended`, seeking shows the sought frame, removing the element drops its frame. |
| WAPI-MED-08 | Unit | `<audio autoplay loop muted>`: starts by itself, wraps instead of ending, has no box. |
| WAPI-MED-09 | Unit | The script API compiles and runs: `new Audio(src)`, `muted`, `loop`, `volume`, `readyState`, `addEventListener` removers, `canPlayType`, `play().then(..)`. |
| WAPI-MED-10 | Unit | `ffvpx.dll` (`FFVPX_DLL` or the target folder's) loads as a decoder-only install (no demuxer, no swscale): `open` says there is no avformat; skipped without the library. |
| WAPI-MED-11 | Integration | The music files (Ogg Vorbis, FLAC, two MP3s; found or downloaded by web-ui `tests/support/media.rs`, see its `docs/building.md` "Test media") open with a duration, rate and channel count and decode finite, non-silent samples; skipped without the files. |
| WAPI-MED-12 | Integration | Each Big Buck Bunny file (240p, 480p, 1080p, 4K VP9 + Opus WebM) opens at its size and decodes N frames (`WEB_UI_MEDIA_FRAMES`, default 60; from `WEB_UI_MEDIA_SEEK` seconds; one quality with `WEB_UI_MEDIA_ONLY`) in increasing time order as valid planes; prints frames per second, ms per frame, the worst frame, the plane layout and size, codecs, decoder name and hardware (informational); a backend that names its decoder knows whether it ran on the GPU; a file the decoder cannot open or one that is absent is skipped. |
| WAPI-MED-13 | Unit | The controls' clock text (`1:05`, `1:02:05`) and filled widths (`50.0%`, clamped). |
| WAPI-MED-14 | Unit | A `<video>` fits its frame with `contain` by default, follows `objectFit` / `objectPosition` (`scale-down` compares the frame's own size), and draws its `poster` (asking the app to load it) until the first frame (web-ui `web_ui_dom/tests/image.rs`). |
| WAPI-MED-15 | Unit | `controls` adds the bar's nodes (`wui-media-controls`, play, time, seek, mute, volume and their fills) to a `<video>` through the reconciler; without it there are none. |
| WAPI-MED-16 | Unit | `accent-color` becomes the seek and volume fills' background and `color-scheme` the bar's `data-scheme`. |
| WAPI-MED-17 | Unit | A player on a source whose backend `open` takes a second: `start` returns within 250 ms, nothing is ready or drawn meanwhile, then `loadedmetadata` state, the first frame and the playback counters (decoded, shown) arrive from the player thread; frames reach the live image as planes and the counters' frame bytes are the planes' (24 for a 4 x 4 NV12 frame, not 64 of RGBA). |
| WAPI-MED-18 | Integration | Windows: the Media Foundation reader on a D3D11 device (GPU decoding, read back) and the software reader decode the same pictures of the 480p and 1080p bunny from 1:00 (mean difference under 2 per channel, the pictures not black); the GPU reader reports hardware and the software one doesn't (`WEB_UI_MEDIA_SAMPLES`; skipped without the files). |
| WAPI-MED-19 | Integration | Windows zero-copy: with a GLES renderer's ANGLE device registered (`set_d3d11_import`), the 480p bunny's GPU picture at 1:00 is a texture (`Picture::Gpu`), published as a shared live image, and the GLES renderer draws it within 2 on average of the software reader's planes (0.03 here); no renderer refused (`WEB_UI_MEDIA_SAMPLES` and EGL; skipped without them). |
| WAPI-MED-20 | Unit | Our own audio decoders' plumbing (web-ui `web_api_media/src/audio_codecs.rs`): 5.1 in Vorbis order downmixes to stereo (the left front alone comes out left only; all channels at full scale stay in range), stereo passes through; Xiph lacing packs the header count and sizes (255 runs); a non-Vorbis header is refused. |
| WAPI-MED-21 | Integration | Windows: every bunny film's audio decodes with sound from the start and after a seek to 2:00, landing at or before the target: the five Opus transcodes (5.1, libopus multistream, downmixed), the H.264 film's MP3 (Media Foundation) and the original's Vorbis (symphonia), where Media Foundation itself has no Opus or Vorbis decoder (`WEB_UI_MEDIA_SAMPLES`; Opus files skipped without `OPUS_SRC`). |
| WAPI-MED-22 | Unit | The software video path's choices (web-ui `web_api_media/src/mf_soft.rs`): Media Foundation's VP8 / VP9 subtypes map to ffvpx's `vp8` / `vp9`, others (H.264) don't; the default thread count is the cores but one, between 1 and 8. |
| WAPI-MED-23 | Integration (benchmark) | Software VP8 on the 4K Big Buck Bunny original: Media Foundation (with `CODECAPI_AVDecNumWorkerThreads` asked of it) against ffvpx fed with Media Foundation's compressed pictures, per thread count and type, and with the in-loop filter skipped; prints fps, ms per picture, the worst, the frame-thread latency and hidden (alt-ref) packets (informational; `WEB_UI_MEDIA_BENCH=all` or `quick` and `WEB_UI_MEDIA_SAMPLES`). |
| WAPI-MED-24 | Integration | ffvpx with 8 frame and slice threads gives the same pictures and times as with one thread, bit for bit, for the 480p VP9 and the 4K VP8 bunny from 2:00, and they match Media Foundation's software decoder's pictures of the same times (mean difference under 1 per channel) (`ffvpx.dll` and `WEB_UI_MEDIA_SAMPLES`; skipped without them). |
| WAPI-MED-25 | Integration | The catch-up switch: an ffvpx decoder skips the in-loop filter while behind and runs it again after (switching once each way), its name says `(loop filter skipped)` meanwhile; through Media Foundation's reader with `SoftChoice::Ffvpx` the decoder's info reports `ffvpx vp8`, software, and follows the switch while pictures keep coming (`ffvpx.dll`; the reader part needs `WEB_UI_MEDIA_SAMPLES`). |
| WAPI-MED-26 | Integration (profile) | E0 of web-ui `docs/research/vp8-faster-decoding.md` on the 4K VP8 original: keyframe interval and token partitions from the frame headers, Media Foundation's packet read time, ffvpx decoding alone and with the planes copied out per thread count, and the copy's ms per picture (informational; `WEB_UI_MEDIA_BENCH=profile`, the film, `ffvpx.dll`). |
| WAPI-MED-27 | Unit | A sample download (web-ui `web_api_media/tests/support/media.rs`, `curl` on a `file:` URL) leaves the whole file and no `.part`; a file of the wrong size or a missing source leaves nothing under the final name. |
| OPUS-01 | Unit | web-ui `crates/opus` (libopus from `OPUS_SRC`): a CELT silence packet (`F8 FF FE`) decodes to 960 silent samples, 1920 on a stereo decoder; an empty packet conceals one of the last packet's length; garbage is an `Opus` error (skipped without `OPUS_SRC`). |
| OPUS-02 | Unit | A 440 Hz stereo sine round-trips through libopus's own encoder and the decoder with its energy kept within 20% (skipped without `OPUS_SRC`). |
| OPUS-03 | Unit | `OpusHead` parses (stereo family 0 with pre-skip 312; 5.1 family 1 with four streams, two coupled, Vorbis mapping), refuses other magic and short mapping tables, and makes its decoders (six channels; reset, output gain); without `OPUS_SRC` making one is `NotBuilt`. |
| WUI-RTR-01 | Unit | A path splits into pathname, `?search` and `#hash` (a lone `?` or `#` is empty) (web-ui `web_ui_router/src/path.rs`). |
| WUI-RTR-02 | Unit | Relative targets resolve from the calling route (`edit`, `../9`, `..` past the root), absolute ones stand with doubled slashes squeezed, a target with only `?search` keeps the current path. |
| WUI-RTR-03 | Unit | Query strings decode `%XX` and `+` and encode back as `encodeURIComponent` does (`a=1&b=x+y`). |
| WUI-RTR-04 | Unit | The most specific route wins (a static segment beats a param, an index route wins at its parent's path), params are percent-decoded, case does not matter by default (web-ui `web_ui_router/src/matching.rs`). |
| WUI-RTR-05 | Unit | A trailing `*` takes the rest (`*` param, the base stops before it); a catch-all route is the not-found; no catch-all and no match gives none. |
| WUI-RTR-06 | Unit | `matchPath` (end or prefix) and `generatePath` (params encoded, a splat filled in) agree. |
| WUI-RTR-07 | Unit | The memory history pushes, replaces, goes back and forward (out of range does nothing), and a push drops the entries ahead (`web_ui_router/src/history.rs`). |
| WUI-RTR-08 | Unit | Initial entries are resolved, the first has the key `default`, the others have their own, an empty list is `/`. |
| WUI-RTR-10 | Unit | A compiled `createRouter` + `<RouterProvider>` renders nested layouts: `Component` of the parent around `<Outlet />`, `useParams()` gives `:id` (web-ui `web_ui_router/tests/main.rs`). |
| WUI-RTR-11 | Unit | A click on a `<Link>` navigates (the layout stays, the outlet changes), and a `useNavigate()` `navigate(-1)` goes back. |
| WUI-RTR-12 | Unit | An unknown path falls to the `*` route (`params["*"]`), and `<Navigate replace>` redirects as an effect of its first render. |
| WUI-RTR-13 | Unit | `useSearchParams` reads the query and its setter pushes a new one; `navigate("edit", { state })` resolves from the route and `useLocation().state` carries the value. |
| WUI-RTR-14 | Unit | `router.navigate`, `{ replace }` and `back()` called from timers outside the tree re-render the app (`useNavigationType`: POP, PUSH, REPLACE) and call `router.subscribe` listeners. |
| WUI-RTR-15 | Unit | `generatePath`, `matchPath`, `useMatch` and `URLSearchParams` (`append`, `delete`, `getAll`, `toString`) work in a compiled program. |
| WUI-RTR-16 | Unit | A `<NavLink>` has the class `active` on its target and below it, not with `end`, and not on other targets. |
| WAPI-NTF-01 | Unit | Events have the web's names (`show`, `click`, `close`, `error`) (web-ui `web_api_notification/src/lib.rs`). |
| WAPI-NTF-02 | Unit | The Windows toast XML escapes the title and body and names the icon as a `file:` URL, `silent` adds `<audio silent>`. |
| WAPI-NTF-03 | Unit | With a fake backend, `new Notification(title, { body, icon, tag, silent })` shows once with those fields, and `show`, `click` and `close` events reach `onshow`, `onclick` and `addEventListener("close")` after the pump (web-ui `web_api_notification/tests/main.rs`). |
| WAPI-NTF-04 | Unit | `close()` asks the backend (and the notification reports `close`), `permission` / `requestPermission()` give `denied` when the backend says so, and a refused notification fires `error` with the reason in `error` and never `show`. |
| WAPI-NTF-05 | Unit | The generated declarations are the web's (`Notification`, `NotificationOptions`, `NotificationPermission`, `onclick`, `close`, `addEventListener`) without the hidden natives. |
| WAPI-NTF-06 | Manual | On Windows, `new Notification("Hi", { body: "there" })` shows a toast; clicking it fires `onclick`, dismissing it `onclose`. On Linux the same through the notification daemon (a click fires `onclick`); on macOS it shows but reports no events. |
| WAPI-MSS-01 | Unit | The facade's metadata JSON gives the title, artist and album and the cover (the artwork image with the most pixels; a path becomes a `file:` URL; empty clears) (web-ui `web_api_media_session/src/lib.rs`). |
| WAPI-MSS-02 | Unit | The OS's controls become the web's actions: a play / pause key is the one the session is not in, `SeekBy` gives `seekOffset`, `SetPosition` gives `seekTime`. |
| WAPI-MSS-03 | Unit | With a fake backend, assigning a `MediaMetadata`, `playbackState` and `setPositionState` reach it (title, cover, state, duration, position, rate), and `metadata` / `playbackState` read back (web-ui `web_api_media_session/tests/main.rs`). |
| WAPI-MSS-04 | Unit | Controls pressed on the fake OS call the handlers set with `setActionHandler` with `action`, `seekOffset` and `seekTime`; a handler set to `null` and an action with none are ignored. |
| WAPI-MSS-05 | Unit | The generated declarations are the web's (`MediaMetadata`, `MediaImage`, `MediaSessionActionDetails`, `navigator.mediaSession`'s `metadata`, `playbackState`, `setActionHandler`, `setPositionState`) without the hidden natives. |
| WAPI-MSS-06 | Manual | On Windows with a window open, setting metadata and `playbackState = "playing"` shows the title in the volume flyout and on the lock screen; the media keys call the handlers. On Linux the player shows in the desktop's media widget; on macOS in Now Playing. |
| WUI-DSK-01 | Unit | A host-set window handle wins, and a process with no window of its own has none (web-ui `desktop_window/src/lib.rs`). |
| WUI-DSK-02 | Unit | Thumbnail toolbar buttons read their JSON (`disabled`, `dismissonclick`, `hidden`, ...) and progress modes parse (web-ui `desktop_taskbar/src/lib.rs`). |
| WUI-DSK-03 | Unit | With a fake backend, `Taskbar.setProgressBar` (0 to 1 normal, below 0 none, above 1 indeterminate, `{ mode }` wins), `setOverlayIcon(path \| null, description)` and `flashFrame` reach it as Electron reads them (web-ui `desktop_taskbar/tests/main.rs`). |
| WUI-DSK-04 | Unit | `Taskbar.setThumbarButtons([{ icon, tooltip, flags, click }])` reaches the backend and a click reports the button's position to its `click` (a position that is no button is ignored). |
| WUI-DSK-05 | Unit | The generated declarations are Electron's (`Taskbar.setProgressBar` / `setOverlayIcon` / `setThumbarButtons` / `flashFrame`, `ThumbarButton`, `ThumbarButtonFlag`) without the hidden natives. |
| WUI-DSK-06 | Manual | On Windows with a window open: `Taskbar.setProgressBar(0.4)` fills the taskbar button's bar, `"paused"` turns it yellow, `-1` removes it; `setOverlayIcon("badge.png", "1")` puts the icon on the button's corner; `setThumbarButtons` shows the buttons under the thumbnail and a click runs its handler; `flashFrame(true)` flashes the button. |
| WUI-GSC-01 | Unit | Electron accelerators parse (`CommandOrControl+Shift+P`, `MediaPlayPause`, `f13`, `Alt+Esc`, `Ctrl+Return`, `Super+7`, `Ctrl+num3`, punctuation); the same shortcut spelled in another order or case has one canonical text (web-ui `desktop_global_input/src/accelerator.rs`). |
| WUI-GSC-02 | Unit | Bad accelerators are refused: empty, no key, only modifiers, two keys, `F25`, `F0`, unknown names, a trailing `+`, `num10`. |
| WUI-GSC-03 | Unit | Windows: canonical key names map to virtual-key codes (letters, digits, F1 to F24, media keys, numpad, arrows) (`shortcut_win.rs`). |
| WUI-GSC-04 | Unit | With a fake backend, `globalShortcut.register` returns true, refuses a duplicate in another spelling and a bad accelerator (neither reaches the OS), `isRegistered` ignores order and case, and a press (media key too) runs its callback; an id that is not ours is ignored (web-ui `desktop_global_input/tests/main.rs`). |
| WUI-GSC-05 | Unit | `registerAll`, `unregister` and `unregisterAll` give the keys back to the backend, free the accelerator for a new `register`, and a late press runs nothing. |
| WUI-GSC-06 | Unit | A key the backend refuses (another program holds it) makes `register` return false and `isRegistered` stay false. |
| WUI-GSC-07 | Unit | With a fake hook backend, `iohook.start()` returns true and `started` follows; keydown / keyup / mousedown / mouseup / mousewheel events reach their listeners with iohook's fields (`rawcode`, `keycode`, `ctrlKey`, `button`, `x`, `y`, `clicks`, `rotation`, `direction`, `amount`); 50 mouse moves arrive as one at the latest position. |
| WUI-GSC-08 | Unit | A listener's remover and `removeAllListeners(type)` silence it, `stop()` reaches the backend, and `start()` again works. |
| WUI-GSC-09 | Unit | A backend that refuses the hooks makes `iohook.start()` return false and `started` stay false. |
| WUI-GSC-10 | Unit | The generated declarations are Electron's `globalShortcut` and iohook's `iohook` (`register`, `registerAll`, `isRegistered`, `unregister`, `unregisterAll`; `on`, `start`, `stop`, `removeAllListeners`, `IoHookEvent`, `IoHookEventType`) without the hidden natives. |
| WUI-GSC-11 | Unit | Windows, no key pressed: `RegisterHotKey` accepts `Ctrl+Alt+Shift+F24`, refuses a second hold, frees it on unregister and takes it again; media keys and Space (with modifiers) register. |
| WUI-GSC-12 | Unit | Windows, no key pressed: the low-level keyboard and mouse hooks install, a second `start` swaps the sink, `stop` removes them (twice is harmless), and they install again. |
| WUI-GSC-13 | Manual | On Windows with an app that registers `globalShortcut.register("MediaPlayPause", ..)` and `"CommandOrControl+Shift+P"`: pressing the keys while another window has the focus runs the callbacks; `iohook.start()` then typing and clicking in another program prints keydown / keyup / mousedown / mousewheel events, mouse moves arrive about once a frame, and `iohook.stop()` ends them. |
| WUI-STO-01 | Unit | Store ids are unique and never 0 (web-ui `web_ui_store/src/lib.rs`). |
| WUI-STO-02 | Unit | `create<S>((set, get, api) => ..)` gives a store; `useBear.use(selector)` reads a slice, a click on an action (`set({..})`, `api.update(fn)`) re-renders the component (web-ui `web_ui_store/tests/main.rs`). |
| WUI-STO-03 | Unit | `createStore` outside components: `setState` merges, `update` takes an updater, `subscribe` gets the new and previous state and its remover stops it, `getInitialState` keeps the first state. |
| WUI-STO-04 | Unit | A component that selects `fish` renders again only when `fish` changes, not for `bears`. |
| WUI-STO-05 | Unit | A selector that builds an array renders again only when an item changed: `useShallow` keeps the old array while the items are `===`. |
| WUI-STO-06 | Unit | `persist<S, Saved>(creator, { name, partialize })` writes `{"version":0,"state":{..}}` to `localStorage` after each `set`, and a second run starts from it (what `partialize` left out starts afresh). |
| WUI-STO-07 | Unit | The generated declarations are Zustand's (`StoreApi<T>`, `StateCreator<T>`, `create`, `createStore`, `useStore`, `useShallow`, `persist`) without the hidden natives. |
| WUI-RTR-17 | Unit | The generated declarations name React Router's API (`RouteObject`, `createRouter`, `useNavigate`, `useParams`, `Link`, `Outlet`, `matchPath`, `URLSearchParams`) and leave the hidden natives out. |
| WUI-PAINT-01 | Unit | `UiTree::paint_generation` stays put while nothing changes (a clock tick with no caret or transition, the same size, an empty commit) and the draw list is the same. |
| WUI-PAINT-02 | Unit | The paint generation moves with a style op, a resize, a `:hover` that restyles, an image's natural size and a drag image. With `set_paint_check(true)` (every `common::Dom` tree) a change that alters the draw list without moving it panics in `draw_list`. |
| WUI-PAINT-03 | Unit | A focused text field's caret blink moves the paint generation at each 530 ms phase change, not between. |
| WUI-PAINT-04 | Unit | Subtree cache: an unchanged draw list is all replayed (nothing walked); after one row's colour changes only that row and the column above it are walked, the other rows replayed. |
| WUI-PAINT-05 | Unit | Replays stay right (each list equals a full walk, the paint check) through a text change, a `:hover` restyle, moving and removing rows, a `z-index` reorder, a class change and an inherited `color` change. |
| WUI-PAINT-06 | Unit | Replays stay right through scrolling an `overflow: auto` container, a word selection and clearing it, and a running `background-color` transition. |
| WUI-PAINT-07 | Unit | Replays stay right as a focused field takes text and its caret blinks. |
| WUI-PAINT-08 | Unit | An absolute box that escapes an `overflow: hidden` parent's clip, and its ancestors, are walked, not replayed; colour changes to it and its sibling draw right. |
| WUI-PAINT-09 | Unit | Damage: none when nothing changed; one row's rect for one row's colour; two rects for two rows apart (under a quarter of the window); `Full` after a resize. With the paint check, every command that differs between two lists lies inside the damage (every `common::Dom` tree). |
| WUI-PAINT-10 | Unit | Damage maps through transforms (a 10 x 10 box in a `scale(2)` parent: 20 x 20) and takes in a `backdrop-filter` blur over the changed box. |
| WUI-PACE-01 | Unit | `window::pacing::interval`: full rate (16.7 ms) while busy and focused, and for `BURST` (1 s) after input even unfocused; the burst ends at 1 s. |
| WUI-PACE-02 | Unit | Idle focused ticks every 33 ms, idle unfocused every 100 ms, animating unfocused at half rate, and minimised / covered once a second whatever else holds. |
| WUI-PAINT-11 | Unit | A colour change skips the layout pass (`layouts_skipped` moves on); so do box shadows, outlines, an inherited text shadow and opacity, with the rects and in-place ink equal to a full pass (the paint check lays out anyway and compares); a height change is laid out and moves the next row. |
| WUI-BATCH-01 | Unit | Plan merging: 30 cards with 30 pictures make 61 draws unmerged and 31 merged (one plain batch, a draw per picture); with one shared picture, 2. The instance count is unchanged and every picture draw holds only picture instances. |
| WUI-BATCH-02 | Unit | A caption box laid over a picture stays after it in the merged plan, and a second picture whose card background is drawn after the first picture doesn't join the first's draw. |
| WUI-BATCH-03 | Unit | GLES: 48 cards with three pictures in turn, and with one picture, render to the same pixels with merging on and off (each frame's time printed with `--nocapture`). |
| WUI-BATCH-04 | Unit | A plan with three picture draws is left unmerged (7 draws); with four it merges (5 draws). |
| WUI-BATCH-05 | Manual | `examples/picture-grid` with `WEB_UI_TRACE=frames`: static mode skips every frame; color mode with 32 pictures draws about 33 calls a frame merged and about 109 with `WEB_UI_BATCH_MERGE=0`, the merged frames drawing in about half the time. |
| WUI-MEMO-01 | Unit | Compiled program: a parent's re-render skips a `memo` child whose props are the same (its render count stays) while a plain child renders again. |
| WUI-MEMO-02 | Unit | A `memo` child renders for new props, for its own state alone (the parent doesn't), and when a context it reads changes value; and skips again after. |
| WUI-MEMO-03 | Unit | A context reader below a `memo` parent that skips renders once when the provider's value changes, and not at all when the provider renders with the same value. |
| WUI-SCROLL-01 | Unit | After a scroll, most rows of a scrolled list replay their cached commands moved (replayed > walked); fractional steps and scrolling back match a full walk to the rounding; text lands where the scroll puts it. |
| WUI-SCROLL-02 | Unit | A row whose colour changes in the same frame it scrolls is drawn with the new colour. |
| WUI-SCROLL-03 | Unit | Rows with a transform (walked: the homography holds the position) and rows with a shadow (ink past the view) draw right through scrolls. |
| WUI-SCROLL-04 | Unit | A card holding its own scroller, scrolling the inner and outer containers, and a smooth scroll frame by frame, all match a full walk. |

## Bot AI (`crates/platypus_ai`)

| ID | Kind | What |
|---|---|---|
| AI-01 | Unit | A* on an open 3D grid walks the straight diagonal; six-connectivity costs the Manhattan distance (`AI-02`). |
| AI-03 | Unit | Walls are walked around through a gap; a sealed goal has no path; `nearest_free` leaves a blocked cell (`AI-09`). |
| AI-04 | Unit | Diagonals don't cut blocked corners unless `corner_cutting` is on. |
| AI-05 | Unit | Per-cell weights steer paths around expensive cells. |
| AI-06 | Unit | Line of sight (3D DDA) sees open space and stops at blocks; smoothing collapses an open path to its two ends (`AI-07`); an expansion limit gives up (`AI-08`). |
| AI-10 | Unit | Steering: arrive comes to rest on the target; flee, separation and pursue (`AI-11`, `AI-12`) go the right way. |
| AI-13 | Unit | An agent follows a smoothed path around a wall to its end without entering a blocked cell. |
| AI-20 | Unit | `NavGrid` handle: a path around a box wall starts and ends at the given points, blocked cells and line of sight agree, and a destroyed grid gives an empty path. |
| AI-21 | Unit | A blocked end or a goal outside the grid gives an empty path. |
| AI-22 | Unit | `Steering` seek, flee, arrive and separation head the right way and stay within `maxForce`. |
| AI-24 | Unit | `Goap` handle: plans in order, tells "no plan" (`canPlan`) from "already met", rejects contradictory actions, and a destroyed planner plans nothing. |
| AI-30 | Unit | GOAP picks the cheapest plan (chopping over buying wood), and costs decide between routes (`AI-31`). |
| AI-32 | Unit | GOAP: a met goal needs no actions, an impossible one no plan; negative goals and effects work (`AI-33`); bad literals and a 65th fact are errors (`AI-34`); the expansion limit gives up (`AI-35`). |
| AI-26 | Unit | `FlowField` / `Swarm` handles: distances are finite round a wall and `Infinity` inside it, agents reach the goal without entering a wall, `positions()` is flat x, y, z, `remove` and `rebuild` take effect, and destroyed handles give nothing. |
| AI-40 | Unit | Flow field distances grow away from the goal (Manhattan on six-connectivity), blocked and out-of-grid cells are infinite (`AI-41`: sealed-off areas have no distance and no direction). |
| AI-42 | Unit | Following the field from a start goes around a wall through its gap to the goal; the blended direction is smooth and at most length 1 (`AI-43`); weights bend the flow round costly cells (`AI-44`). |
| AI-45 | Unit | A crowd of 150 reaches a goal round a wall without entering a blocked cell; separation keeps a crowd started in one spot spread out (`AI-46`); `remove` swaps the last agent in (`AI-47`). |
| AI-29 | Unit | `Htn` handle: methods are tried in the order added and the first that works wins (a coin means buying even though chopping is cheaper), `methods()` records the choice, unknown tasks and duplicate names are refused, `unknownSubtasks` lists missing subtasks, and a destroyed planner plans nothing. |
| AI-50 | Unit | HTN: methods are tried in order and the first that works wins, even when a later one is cheaper (the author's priority, not the cheapest). |
| AI-51 | Unit | HTN: method conditions see the world as the earlier steps of the plan leave it (no walking where already standing). |
| AI-52 | Unit | HTN: a failed branch, whether at once or only deeper down, backs up to the next method. |
| AI-53 | Unit | HTN: recursion works; a method that only calls itself is cut by the step budget and left recursion that grows the list by the depth limit. |
| AI-54 | Unit | HTN: an empty plan has cost 0; an unknown root, a taken name, a method on a primitive and contradictory literals are errors; a method naming a task that never exists is skipped and reported. |
| AI-55 | Unit | HTN: the plan records the methods it used, in order. |
| AI-31 | Manual | `examples/goap-demo` under both planners (headless, six scenarios): all finish with no villager step inside a blocked cell; with a coin GOAP chops (16.3 s) and the HTN buys (8.4 s); the shed to forest route goes through the crossroads on the roads (checked 2026-11-09). The route line and the overlay switch were checked in a screenshot, not in a live window. |
| AI-48 | Unit | A crowd agent standing in a cell that becomes blocked is put on the nearest free ground (keeping its height) and goes on to the goal. |
| AI-28 | Manual | `examples/rats` half-height gate: closing it at 4.5 s on a headless run left no rat inside the gate cells; with pile up on, 149 rats had climbed over by 40 s (about four a second) and 234 of 300 were past the gate, all 300 reached the cheese after a while (checked 2026-11-09). The pile's look and the P / B keys were not checked in a live window. |
| AI-27 | Manual | `examples/rats` (a maze with a swarm on a flow field) and the 3D `examples/goap-demo` render in `--screenshot` runs. |
| AI-25 | Manual | `examples/goap-demo` (a villager walks a GOAP plan) and `examples/wildlife` (a 3D meadow of GOAP rabbits and foxes: hopping, pond, rocks, Tab stats) render in `--screenshot` runs (checked 2026-11-09); `wildlife` runs headless for several minutes with births, kills and deaths logged and both species surviving about five minutes before migration tops them up. Hopping and the keys were not checked in a live window. |
| AI-23 | Manual | `platypus-build build examples/bot-nav` compiles scripts calling `NavGrid` and `Steering` (checked 2026-11-08; not yet run in the app). |

## M8 — Multiplayer (`docs/research/multiplayer.md`)

| ID | Kind | Checks |
|---|---|---|
| M8-HLS-01 | Unit | `--headless` and `--tick-rate N` parse (default 60 iterations a second); a rate outside 1..=1000 or not a number is refused. |
| M8-HLS-02 | Unit | The headless loop pacer waits for its deadline, and a loop that fell far behind skips the missed deadlines instead of bursting. |
| M8-NET-01 | Unit | Loopback: connect reaches both sides, data keeps its order across channels, disconnect tells both sides and later sends fail, connecting to nothing or listening twice is refused. |
| M8-NET-02 | Unit | `Conditioned`: latency delivers at exactly the configured time; unreliable loss drops while reliable arrives late and in order; a bandwidth cap spaces messages by size; a blackhole swallows everything with the connection open; sequenced channels never deliver an older message after a newer one; burst loss comes in runs near the rate; the same seed replays the same run. |
| M8-NET-03 | Unit | `Conditioned` faults: `Disconnect` closes the connection, `Freeze` holds all traffic until it ends, `CorruptNext` flips one bit in exactly the next received messages; a goodbye sent before a close still arrives first. |
| M8-NET-04 | Unit | The wire `Reader` / `Writer`: values round-trip, varints use the fewest bytes, truncated or hostile input (overlong varints, a gigabyte string length, bad UTF-8) returns `None` and never panics. |
| M8-NET-05 | Unit | Session handshake: a matching client joins and messages flow both ways; a schema, game-version or protocol mismatch is refused with its reason; a full server refuses the next player. |
| M8-NET-06 | Unit | Session liveness: round-trip time is measured from heartbeats (50 ms each way gives about 100 ms); a silent client times out, keeps its slot, and loses it after the grace; a returning client with its token inside the grace resumes the same player id; after the grace or with a wrong token it is a new player; a clean leave frees the slot at once. |
| M8-NET-07 | Unit | Session robustness: a connection that never says hello is dropped after the handshake timeout, garbage packets are counted and ignored, and a corrupted hello never takes the server down. |
| M8-NET-08 | Unit | QUIC (`platypus_net_quic`, real localhost sockets): every channel carries data both ways; reliable messages keep their order and a 3 MiB unordered one arrives whole; an oversize datagram is refused and unknown peers error; certificate fingerprints round-trip through text. |
| M8-NET-09 | Unit | QUIC trust and close: a client pinning the wrong fingerprint never connects (a `Disconnected` error, no `Connected`); a reliable message sent just before `disconnect` arrives before the close. |
| M8-STM-01 | Unit | `Steam` with no backend installed: every call is a no-op (`isAvailable` false, achievements and lobbies refuse, lists empty). |
| M8-STM-02 | Unit | `Steam` app id, user id and rich presence reach the backend. |
| M8-STM-03 | Unit | Unlocking an achievement stores it, clearing locks it; stats set and read back (unknown stat is 0). |
| M8-STM-04 | Unit | A created lobby is found by its data filters and joined again by the id string a search gave. |
| M8-STM-05 | Unit | Joining a closed or unknown lobby ends in status `failed`. |
| M8-STM-06 | - | Removed: there is no default app id any more (another game's would meet its real players). |
| M8-STM-07 | Unit | `platypus_steam`: lobby kinds map to Steam's lobby type numbers. |
| M8-STM-10 | Unit | The Steam library loader: a missing library is an error, not a crash; it is looked for beside the program first, then in the game's `steam/` folder and the game folder, then on the system's path. |
| M8-STM-11 | Unit | Lobby create / join / search results decode with the platform's struct layout (Windows aligned, elsewhere packed to 4); failures carry Steam's reason. |
| M8-STM-12 | Unit | Each pending Steam call only accepts the result type it was started for. |
| M8-STM-13 | Unit | `platypus-build` Steam library lookup: a name per desktop platform; found in `steam/`, then the game folder, then beside the host; an explicit `--steam-library` wins and a missing one is an error. |
| M8-STM-14 | Unit | `package`: a game with `steam.appId` gets the Steam library beside its exe; no library found is a warning, not an error; a game without `steam` gets none even when one lies around. |
| M8-STM-15 | Unit | Steam events (`steam_events`): taken once, oldest first, read as JSON with string ids; the queue is bounded; `+connect_lobby <id>` and `+connect <text>` are read from the launch command line. |
| M8-STM-16 | Unit | A second player in a shared `MemoryWorld`: finds, joins, chats and leaves; the host gets `memberJoined` / `chat` / `lobbyData` / `memberLeft` events, a chat reaches the sender too, only the owner changes lobby data. |
| M8-STM-17 | Unit | Ownership passes to the next member when the owner leaves; an empty lobby is gone. |
| M8-STM-18 | Unit | A full, closed or missing lobby turns a player away with a reason in `lobby().error`. |
| M8-STM-19 | Unit | An invite reaches the friend and is accepted by joining the lobby id; not to yourself, an unknown user or a member; a private lobby is joinable by id but not searchable. |
| M8-STM-20 | Unit | A player who drops is reported to the others as `disconnected`. |
| M8-STM-21 | Unit | Search visibility: friends-only lobbies are listed to others but not their owner; private and invisible ones never. |
| M8-STM-22 | Unit | Events sent by Steam itself (join request, connect request, overlay) arrive once through `pump`. |
| M8-STM-23 | Unit | The overlay calls say whether there is an overlay; the invite dialog needs a lobby. |
| M8-STM-24 | Unit | `Steam.sendLobbyMessage`, `takeEvents`, `inviteToLobby`, the overlay calls and `launchLobby` / `launchConnect` through the installed backend; all no-ops without one. |
| M8-STM-25 | Unit | `platypus_steam::events`: the lobby and friends callbacks (invite, data update, chat update, chat message, join requested, connect requested, overlay) decode from their bytes at the SDK's offsets; the strongest leave reason wins; short bytes and unknown ids decode to nothing. |
| M8-STM-26 | Manual | Against the real Steam client as a test app (`PLATYPUS_STEAM_APP_ID=480 cargo test -p platypus_steam a_private_lobby_of_one -- --ignored --nocapture`, library on the path): a private lobby of one gets its own chat message back as a `chat` event and a data change as `lobbyData`; leaving is quiet; the overlay is off unless Steam started the game. Checked 2026-11-13. |
| M8-STM-27 | Unit | `platypus_steam::sockets`: the connection-status callback decodes (connection, listen socket, state, end reason and note) at the offsets measured from the SDK's bindings: the info starts at byte 8 on Windows and 4 elsewhere. |
| M8-STM-28 | Unit | Steam transport frames: each channel's tag byte, the sequenced channel's counter, malformed frames refused. |
| M8-STM-29 | Unit | Steam transport on a fake wire: a client connects to a listening Steam id and virtual port; both sides hear `Connected`; the server knows the client's Steam id. |
| M8-STM-30 | Unit | Every channel carries data both ways; reliable messages keep their order. |
| M8-STM-31 | Unit | A sequenced message older than one already delivered is dropped, with the counter allowed to wrap. |
| M8-STM-32 | Unit | Sending to no one, or too much (unreliable over 1200 bytes, any over 512 KiB), is an error; right at the limit goes through. |
| M8-STM-33 | Unit | A disconnect: the closing side hears `Disconnected(Local)`; the other gets the goodbye message first, then `Disconnected(Remote)` (a connection that closes in the same batch as its last message loses nothing). Mutation-checked: handling closes before messages fails it. |
| M8-STM-34 | Unit | Connecting to a Steam id that is not listening ends with `Disconnected(Error(reason))`. |
| M8-STM-35 | Unit | Two clients of one server get their own peers and their own messages; their connection events never cross. |
| M8-STM-36 | Unit | Dropping a transport closes its connections (lingering) and its listen socket; the peer hears `Remote`. |
| M8-STM-37 | Unit | A server that cannot accept closes the connection; the client hears why; the server never announced a half-open peer. |
| M8-STM-38 | Unit | Reliable channels are sent reliably, the two unreliable ones unreliably and may be lost. |
| M8-STM-39 | Unit | A path problem ends the connection with Steam's reason. |
| M8-STM-40 | Unit | A `Session` handshakes and exchanges messages over the Steam transport (fake wire). |
| M8-STM-41 | Manual | Against the real Steam: a listening transport and a client connecting to the same player's Steam id come up on both sides, every channel carries data, the goodbye arrives before `Disconnected(Remote)` (`PLATYPUS_STEAM_APP_ID=480 cargo test -p platypus_steam on_the_real_steam -- --ignored --nocapture`). Checked 2026-11-13. |
| M8-STM-42 | Unit | `Network.connect` addresses: `steam:<id>[:<port>]` is told from QUIC ones and read; a Steam server without the feature or without a connection is a plain error. |
| M8-STM-43 | Manual | Against the real Steam: a full `Session` handshake and a message each way over the Steam transport (17 ms). Checked 2026-11-13. |
| M8-RTC-01 | Unit | The web APIs linked into `platypus_engine_api` (`web_apis`) are part of `manifests()`, and `linked()` / `webrtc_linked()` say what is there. |
| M8-RTC-02 | Integration | A game opens an `RTCDataChannel` between two `RTCPeerConnection`s of the same process through the real `platypus-app --headless` and gets "echo hello" back (loopback ICE). |
| M8-RTC-03 | Integration | A game that only names `Promise.allSettled` compiles and runs with the web APIs linked (web-ui `M9-TS-3772`..`3774`: a module's own `Blob`, `allSettled` and `WeakRef` classes). |
| M8-RTC-10 | Unit | `LobbySignaller` over a lobby chat: a message reaches only its addressee (`rtc:<to>:<text>`), never echoes to the sender, and chat that is not signalling is ignored. |
| M8-RTC-11 | Unit | `MemoryHub` routes signalling by address and drops what is sent to nobody. |
| M8-RTC-12 | Integration | Two `WebRtcTransport`s over loopback WebRTC: every `Channel` carries data both ways. |
| M8-RTC-13 | Integration | Reliable messages keep their order (200 in a row, then a 12 KB one); a message over the limit is `TooLarge`, an unknown peer `UnknownPeer`. |
| M8-RTC-14 | Integration | A disconnect reaches the other side as `Disconnected(Remote)` after the reliable goodbye; the closing side sees `Local`; neither lists the peer afterwards. |
| M8-RTC-15 | Integration | Offers to a transport that is not listening, or whose `listen` limit is reached, are ignored. |
| M8-RTC-16 | Integration | A `Session` handshake and messages both ways over WebRTC. |
| M8-RTC-17 | Integration | Dropping a transport with a peer connected is prompt, and the other side sees `Disconnected(Remote)`. |
| M8-RTC-18 | Unit | Lobby chat starting with `rtc:` goes to the host's signalling queue (`take_signals`) and never to scripts. |
| M8-RTC-19 | Unit | `webrtc:<Steam id>` addresses are told apart from QUIC and `steam:` ones and read; bad ones are errors. |
| M8-RTC-20 | Unit | Without Steam or a lobby, `Network.startWebRtcServer` is a plain error. |
| M8-RTC-21 | Integration | Two players in a shared in-memory Steam lobby (a thread each) connect over WebRTC, their offer, answer and candidates travelling as lobby chat, and echo a message. |
| M8-VOX-01 | Unit | A 44.1 kHz microphone sine goes through the codec (resampled to 48 kHz mono, Opus, decoded) and comes out at the same pitch. |
| M8-VOX-02 | Unit | Silence is not sent; the gate hangs on for a few frames after speech stops. |
| M8-VOX-03 | Unit | Push-to-talk off and mute send nothing and resume cleanly. |
| M8-VOX-04 | Unit | A peer's volume and mute apply when read, and its buffer stays bounded (0.5 s). |
| M8-VOX-05 | Unit | A garbled packet is ignored; the input gain scales the signal. |
| M8-VOX-07 | Unit | `Voice` calls queue requests for the app, and with no codec installed do nothing (no panic). |
| M8-VOX-08 | Unit | With a codec installed, `setMuted` / `isMuted` and `isSpeaking` / `isSelfSpeaking` work. |
| M8-VOX-09 | Unit | `NetHost`: a client's voice reaches the server and the other client tagged with who spoke (not back to the speaker). |
| M8-VOX-10 | Unit | The app drains a speaker's decoded voice into a mixer instance (0x7f000000 + player); a leaver's instance stops. |
| M8-VOX-11 | Manual | Two players with real microphones and speakers (`examples/net-voice`): each hears the other, push-to-talk and mute work, the microphone picker switches devices, `attach` makes a voice positional. |
| M8-VOX-12 | Unit | `Voice.refreshDevices` / `setInput` queue requests for the app; `inputDevices` returns what it found; the meter reads 0 while voice is off. |
| M8-VOX-13 | Unit | When a player leaves, the other clients get a `VoiceGone` (a client otherwise only learns of players by their voice). |
| M8-VOX-15 | Unit | A joining client is told who is there (the server by its `setLocalName`, the others by name), and the others are told who joined. |
| M8-VOX-16 | Unit | `Voice.players` / `playerName` list the roster by id until a player leaves or the session ends. |
| M8-NET-30 | Unit | A client whose transport never reaches a server gives up once with a `TimedOut` disconnect. |
| M8-VOX-14 | Unit | A `Network` session keeps the game running in the background whatever `runInBackground` says; a host dialog still pauses it. |
| M8-STM-08 | Manual | `platypus_steam` against the running Steam client (`PLATYPUS_STEAM_APP_ID=<your id> cargo test -p platypus_steam -- --ignored`): connects as that app and reports the app and user. |
| M8-STM-09 | Unit | `project.json` `steam` is on only as an object with a non-zero numeric `appId`; `false`, `null`, `true`, `{}` and a text id leave it off. |
| M8-NET-10 | Unit | A `Session` handshakes and exchanges messages in both directions over real QUIC with a pinned certificate. |
| M8-REP-01 | Unit | Replicated values: every type round-trips; quantised floats are whole steps and make small changes equal (and the wire smaller); bad values (a bad bool byte, an `i32` past its range, truncation) read as `None`. |
| M8-REP-02 | Unit | The schema hash follows everything that changes the wire (names, types, quantisation, owner-write, order); `check` refuses duplicate classes or fields and more than 64 fields. |
| M8-REP-03 | Unit | `Value::lerp` blends floats, vectors and rotations (normalised, shorter arc) and steps other types at the halfway point. |
| M8-REP-04 | Unit | Replication: a spawned object and its changes reach the client; after an acknowledgement only changed fields are sent, and nothing is sent when nothing changed. |
| M8-REP-05 | Unit | Two clients converge on the server's values through 40 % loss of states and acks while values change and change back (the baseline is rebuilt from stored states, not from the latest). |
| M8-REP-06 | Unit | A state that names an object the client has not spawned yet is dropped and never acknowledged; once the spawn arrives the same state applies. |
| M8-REP-07 | Unit | Interest: an object spawns on a client when it comes into view and despawns when it leaves. |
| M8-REP-08 | Unit | Owner-written fields: the owner's write reaches the server; a non-owner, a server-only field, and a forged message for another player's object are all refused; the owner reads its own pending write at once. |
| M8-REP-09 | Unit | Ownership transfer reaches every client that knows the object and moves the right to write owner fields. |
| M8-REP-10 | Unit | A state of 400 objects splits into datagram-sized chunks (each under 1100 bytes) and a client behind 10 % loss still converges. |
| M8-REP-11 | Unit | Interpolation blends between the two ticks around a fractional render tick for fields marked `interpolate`, steps for others, and clamps to the nearest state outside the stored range. |
| M8-REP-12 | Unit | Random garbage fed to the replica client and server never panics, and replication keeps working after it. |
| M8-HOST-01 | Unit | `NetHost` over loopback: two players join, the server spawns an object, both clients get the spawn and its values, and only the owner sees `is_mine`. |
| M8-HOST-02 | Unit | RPCs follow the schema: the owner's `Server` RPC runs, a non-owner's is dropped (counted) unless the RPC allows anyone; the server's `Owner` RPC reaches only the owner and `All` reaches everyone who knows the object; wrong-direction and unknown calls are errors for the caller. |
| M8-HOST-03 | Unit | A client sending more than the allowed RPCs a second has the excess dropped and counted (120 run, 180 dropped of 300). |
| M8-HOST-04 | Unit | Malformed RPC packets (empty, unknown id, absurd argument count, bad value tag) are dropped and counted, never delivered. |
| M8-HOST-05 | Unit | A player that drops and returns with its token gets the same player id (`resumed`) and every spawn again, still owning its object. |
| M8-HOST-06 | Unit | Replication and reliable RPCs work over a link with 80 ms latency, jitter, 15 % burst loss, duplication and reordering; the final value matches the server's. |
| M8-API-01 | Unit | `Network.defineClass` / `defineRpc` parse their text forms (types, `q=`, `owner`, `lerp`, `anyone`, `unreliable`), refuse bad text with a reason in `lastError`, and redefining replaces. |
| M8-API-02 | Unit | RPC arguments round-trip through their text form (`f:` `i:` `b:` `s:` `v:` `q:` `r:`); malformed ones decode to nothing. |
| M8-API-03 | Unit | Through the namespace a script's server spawns an object, sets and reads every field type, sees a client's join and RPC as event lines, and calls an RPC back; setting a field of the wrong type or a server RPC from the server fails with a reason. |
| M8-API-04 | Unit | `startServer` / `connect` / `disconnect` queue requests for the app (with defaults); every call without a host fails cleanly; `report_error` reaches scripts as an `error` event. |
| M8-API-05 | Unit | `debugConditions` slows a wrapped transport (a join cannot arrive sooner than the latency) and `debugFault` freezes, blackholes, corrupts and disconnects it; bad fault text is refused. |
| M8-APP-01 | Unit | The app's address parsing: loopback needs no pin, a remote address needs `#<64 hex digits>`, and bad pins or names are refused. |
| M8-HLS-03 | Manual | `platypus-app examples/hello --headless --tick-rate 1000 --frames 2000` runs the game's scripts to the end with no window and no GPU device (checked 2026-11-08); `examples/physics --headless --frames 180` takes about 3 s at 60 iterations a second. |
| M8-HLS-04 | Unit | The stop-signal handler (Ctrl+C / Ctrl+Break / console close, SIGINT / SIGTERM) installs twice harmlessly and a request is seen by the headless loop, which ends and lets the app close the network. |
| M8-REP-13 | Unit | A quantised rotation is one `u32` in smallest-three form (4 bytes, not 16): within 0.2 degrees of the original, `q` and `-q` the same rotation, and idempotent (what the server stores is exactly what the client reads). |
| M8-HOST-07 | Unit | Network time: `tick_rate`, `tick` and `time` agree between a server and a client to within a tick, none before the first tick, and both clocks advance in real time. |
| M8-HOST-08 | Unit | A spectator joins (`PlayerJoined.spectator`), sees the world's objects, and its RPCs are refused (counted) where a player's would run. |
| M8-NET-11 | Unit | Spectators have their own limit beside the player limit (each full side turns away a newcomer of its kind) and the server can tell which is which; the hello carries the role (protocol 2). |
| M8-NET-12 | Unit | QUIC transport endings (`platypus_net_quic`, real sockets): a remote that goes away ends the connection (`Remote` or `TimedOut`) and neither side's drop hangs; dropping with peers connected takes under 2 s; a transport dropped by a thread-local destructor (as at the end of the program) does not panic. |
| M8-APP-02 | Unit | A packaged game gets no fault injector (`set_debug_allowed(false)`): `Network.hasDebug()` is false there. |
| M8-DEC-01 | Unit | `@sync` fields become getters and setters over `Network.get*` / `set*` of the object's `netId`, and the class gets `defineNetwork` (the schema text: types, `q=`, `owner`, `lerp`, `int`), `spawnNet` and `netInit` (the initial values); the decorators are gone from the text. |
| M8-DEC-02 | Unit | `@rpc` methods get a wrapper that sends the call (or runs it where it lands), the original body under `__rpc_<name>`, and an arm in `netDispatch` that decodes the arguments; the base class and helpers are added once. |
| M8-DEC-03 | Unit | Misuse is refused with the reason: no `NetworkBehaviour` base, an unsupported field or parameter type, a bad RPC target or return type, an option that is not a literal, another decorator beside `@sync`; a program with no decorators, or that does not parse, is left alone. |
| M8-DEC-04 | Manual | `examples/net-decorators` (a decorated class compiled by the host) as a headless server and a headless client: the client's `bump` runs its body on the server, the server's `announce` runs on the client, and the client reads the replicated `value`. |
| M8-ARENA-01 | Manual | Prediction in `examples/net-arena`: a headless bot with `--lag 200 --loss 5 --verbose` walks by its own predictions, the server confirms inputs by `seq`, and the log counts the corrections (few; each replays the unconfirmed inputs); no figure jumps on screen. |
| M8-PHY-01 | Unit | Rewindable physics (`platypus_physics`): a world of a knocked stack of boxes is snapshotted, stepped on 120 steps, restored (every body's pose equals the snapshot's) and stepped the same 120 steps again: the poses are bit for bit the first run's. |
| M8-PHY-02 | Unit | A restore tells scripts every moving body's pose (a batch matching the restored world), forgets bodies made after the snapshot, and can be repeated from the same snapshot. |
| M8-PHY-03 | Unit | `Physics.snapshot` / `restore` / `dropSnapshot` / `snapshotCount` with objects on rigidbodies: the objects go back with the world, stepping on repeats the same steps, a freed or unknown snapshot is refused and its place is reused. |
| M8-PHY-04 | Manual | `platypus-app examples/rewind --headless --tick-rate 600 --frames 6000 -- --demo --debug`: 42 crates standing, 27 after two shots, 42 again (the top crate back at the same coordinates) after the rewind, then stable; the snapshot buffer empties to one while rewinding and fills again after. |
| M8-ARENA-03 | Manual | Arena bots with `--verbose`: the killcam starts when a bot is killed (`killcam of 3.5 s from <killer>`, with the frames and shots on the tape) and ends at the respawn; each of a client's own beams is drawn at once and the server's copy skipped (`the server confirmed it`); the crates and the car are shoved by players (the server's pusher capsules); no errors. |
| M8-ARENA-02 | Manual | Roles in `examples/net-arena`: `--host` (a listen server whose window also plays as player 0), `--watch host:port` (a spectator: no body, no HUD parts, an orbiting camera) and `--connect` against a dedicated `--headless -- --server`. |

## M11 — Engine core gaps (`docs/research/engine-gap-review.md`)

| ID | Kind | What |
|---|---|---|
| M11-JOB-01 | Unit | The worker pool (`platypus_jobs`) starts once with workers named `platypus-job-N`; a second `init` keeps the first size. |
| M11-JOB-02 | Unit | `par_chunks_mut` covers every item once, each chunk at its own items; a list shorter than a chunk runs as chunk 0 on the caller. |
| M11-JOB-03 | Unit | `par_map` and `map_parts` keep the input order, for short and long lists. |
| M11-JOB-04 | Unit | `PLATYPUS_JOBS` sets the pool size; 0 or junk falls back to the machine's threads; the size is capped at 32. |
| M11-JOB-05 | Unit | rapier's parallel solver (`parallel` feature, on the pool) steps 48 stacks of 8 boxes (separate islands) to the same poses and the same contact events, in the same order, every run. |
| M11-JOB-06 | Unit | The fixed-tick clock follows `Time.timeScale`: half speed runs half the ticks over the same real time, 0 none, 2 twice as many; the frame's own length stays real time. |
| M11-JOB-07 | Unit | `Physics.asyncSimulation`: six stacked boxes stepped 90 ticks on a worker end bit for bit where steps in turn leave them; while a step runs the object shows the last tick, a raycast finishes it first (the object moves with it), a script's move made meanwhile stays and the body follows it on the next step, contacts arrive once it finishes, and a reset steps in turn again. On `examples/threads` (windowless bench, 400 frames) a frame went from 10.6–11.1 ms to 9.3–9.5 ms. |
| M11-JOB-08 | Unit | Skinning prep on the pool: 80 skeletons of 64 bones (past the pool threshold) get the bone matrices the one-by-one rule gives (world matrix times inverse bind pose), and again after every other figure moves (the others kept). The 1,000-figure crowd's bone work went from 3.3–4.4 ms to 1.6–1.9 ms a frame (`v: bones` in `PLATYPUS_WORLD_TIMES`). |
| M11-JOB-09 | GPU | The render thread (`render_thread.rs`): three frames handed to it run there, not on the game thread, in order, and the renderers come back when asked for; with the thread off a frame runs at once on the calling thread. Windowless benches (`PLATYPUS_RENDER_THREAD=0` against the default): the 1,000-figure crowd 40–54 ms to 31–32 ms a frame, `examples/threads` 10.9 to 9.1 ms, draw-calls at 100k blocks 17.5 to 14.5 ms. |
| M11-ASY-01 | Unit | `Background` tasks run on a worker and come back by ticket in start order from `wait_all`; a panic comes back as an error naming it. |
| M11-ASY-02 | Unit | Finished tasks are taken without waiting for those still running. |
| M11-ASY-03 | Unit | A texture loaded in the background comes back with the mip chain `set_texture` would build (`CookedTexture::from_data`), bit for bit. |
| M11-ASY-04 | Unit | A cancelled or re-requested texture's old load is dropped (only the latest arrives); an unreadable file comes back as an error. |
| M11-ASY-05 | Unit | Finished textures go up within the frame's 64 MB budget (four 16 MB textures), the rest the next frame. |
| M11-ASY-06 | Unit | The placeholder drawn while a texture loads is one flat texel: mid grey for colours, a flat normal for data. |
| M11-ASY-07 | Unit | `WorldViews`: a file texture and a glTF model load in the background (the ops return at once, a placeholder is queued, `needs_world` holds while loading); `finish_loads` gives the texture's size and the model's description and queues their uploads; a texture removed while loading never arrives. |
| M11-ASY-08 | Unit | The load counter (`Assets.pending` / `progress` / `whenAllLoaded`): a key in flight counts once, ending an unknown key does nothing, progress runs over the batch, the waiters hear the batch end (at once when idle), failures are counted, and the next load starts a new batch. |
| M11-ASY-09 | Unit | Scene and prefab file requests (data assets too) are pending until the host answers, read or failed; `whenAllLoaded` resolves after the last one. |
| M11-ASY-10 | Unit | Audio clips decoded on the pool: a `play` and a `set` on a clip still decoding wait and run in order once it arrives (the volume applies); clips that fail to read or decode end their waiting playbacks; unloading a clip mid-decode drops it and ends its playbacks; `audio.load` is pending in `Assets.pending` until the host reports the clip ready. |
| M11-ASY-11 | Unit | Scene and prefab files read on the pool: scenes come back in request order (a missing file is an error in its turn), a scene waits for one asked before it that is still being read, prefabs come as they are read, and a request still listed is not read twice. |
| M11-ASY-12 | Unit | Scene files are parsed on the worker that reads them: the game thread gets parsed data, and a file that isn't JSON fails in its turn with "not a scene: ...". |
| M11-STR-01 | Unit | `SceneStreaming`: cells within the load distance load nearest first, `maxLoading` at a time; a cell between the load and unload distances stays; past the unload distance it unloads with its objects. |
| M11-STR-02 | Unit | A cell left behind while loading unloads when it arrives; a tile is moved to its cell's corner; a failed cell is not asked for again; `clear()` unloads every cell. |
| M11-STR-03 | Unit | Two tiles sharing one file, loading at once, each get their own scene at their own corner (promises settle by request), and nothing is left behind after `clear()`. |
| M11-STR-04 | Unit | Cells with a height range are measured in 3D from a focus with a height (a cave below loads only when the focus goes down, the ground unloads); of two cells as far either side, the one the view direction faces loads first. |
| M11-STR-05 | Unit | A memory budget lets only the cells that fit load (nearest first); lowered below what is loaded, the farthest loaded cells unload though they are inside the unload distance, and nothing more loads. |
| M11-TEX-01 | Unit | The wanted mip level gives about a texel a pixel: coarser for fewer pixels, finer when tiled or with a bias, level 0 with the camera inside. |
| M11-TEX-02 | Unit | Streamed textures start at their 64-texel level, sharpen when drawn (one big upload a frame), fit the memory budget by giving up their biggest levels, and the one out of view gives up first. |
| M11-TEX-03 | GPU | With streaming on, a 1024 texture far away keeps under 1% of its chain, filling the view keeps far more, a small budget holds it down, switched off it goes back whole, and on again it streams as before; scripts still see its full size. |
| M11-TEX-04 | Unit | With a source that reads levels alone, a streamed texture keeps in memory only the levels on the GPU; a draw wanting it whole reads them back (then they go up), a far draw lets them go again, switching off reads them back at once; without a source the chain stays whole. A cooked texture file's levels read alone match the whole file's. |
| M11-TEX-05 | Unit, GPU | UV density is the square root of UV area over surface area (a 2 m square mapped once: 0.5, tiled 4x: 2; no UV area: 0); a part of a texture across a box wants a coarser level; a texture loaded while streaming was off is made again from its source once (and, on the GPU, streams when it is switched on). |
| M11-DAT-01 | Unit | A data asset made from a prefab file's text sits under a switched-off holder (inactive), flagged `HideAndDontSave`, survives a single-mode scene load, and is gone after `unload`; bad text is an error. |
| M11-DAT-02 | Unit | `DataAssets.load`: two loads of one path make one file request and both get the same object; a later load answers at once without a request; a missing file rejects. |
| M11-SAV-01 | Unit | `SaveGame` in memory: a save brings the scenes and the data string back after the world changed; slots are listed by their file-safe names, deleted, and a missing slot fails to load; a data-only save leaves the scenes as they are and sets the data. |
| M11-SAV-02 | Unit | `SaveGame` in a folder: slots are files there; an old save's version is read, the game migrates its text and loads it with `loadText`. |
| M11-DAT-03 | Unit | A data asset whose file names another (`{"$data": path}`) waits for it, which is read once, and its property is that asset's component; a scene file naming it resolves the same way, and saving the scene writes the reference back as `$data`. |
| M11-DAT-04 | Unit | A data asset loaded by `guid:<guid>` is the one at its path; `file_json` writes it although it is flagged don't-save; a changed file sets the new values on the same object and component; `save_all` / `restore_all` (a script hot reload) bring it back with them. |
| M11-DAT-05 | Unit | A scene file naming a data asset that isn't loaded waits (no objects yet, a file request for the data asset) and is built once it loads, its reference resolved without a warning. |
| M11-SAV-03 | Unit | `persist` and a save of chosen objects: loading it puts the persistent object back as saved and leaves the rest of the scene as it is now; the new object is persistent; `persist(o, false)` unmarks it. |
| M11-SAV-04 | Unit | A save's header carries the play time, which a load carries on; with `screenshots` on, a save asks the host once for `saves/<slot>.png`, `screenshotOf` gives it as a data URL, and deleting the slot removes it. |
| M11-SAV-05 | Unit | With `cloud` on, a save goes to the cloud store too; a cloud copy saved later wins on load and is kept locally; `slots` lists both sides; with it off, only the local slots. |
| M11-GPU-01 | Unit | The shared instance store keeps one entry per renderer: replaced in place, removed with the last moved into the gap; a list a view still holds stays as it was (copy on write); change marks are taken once. |
| M11-GPU-02 | Unit | `WorldViews`: simple renderers go to the shared list, not each view's meshes; a frame with nothing changed rewrites nothing (the same list); a moved object's entry follows it and a removed renderer's entry goes; switching an object off and on only flips its flag (no rewrite); a renderer put in a LOD group leaves the list and is built per frame. |
| M11-GPU-03 | GPU | A shadow-lit plane and 24 boxes drawn through a view's shared list give exactly the picture they give as the view's own meshes; after one entry changes colour with a new stamp, the same renderer (its kept copies) draws exactly what a fresh one draws; the renderer culls on the GPU wherever the device has `INDIRECT_FIRST_INSTANCE`, and with every third box moved out of view the GPU-culled picture is still the CPU's. |
| M11-GPU-04 | Unit | With only moves since the last check, only the moved objects' entries are checked (a moved one is remade); a layer change, other inputs changing or a new scene make it walk every entry again; the inputs' digest ignores order. |
| M11-GPU-05 | Unit | A camera's shown list built on the pool for 6000 entries is the serial one, in list order (inactive and masked-out entries left out), a frustum drops the boxes outside it and counts them, and writes move the store's version. |
| M11-GPU-07 | GPU | With occlusion culling, the first frame keeps all 41 shared entries (no pyramid yet), the next keeps only the wall in front of the 40 boxes, both with the picture drawn without it; a camera that moved skips the test. |
| M11-LOD-01 | Unit | Generated LODs (`mesh_lods.rs`): a dense mesh gets three coarser levels, each saving at least a fifth of the triangles before it, with growing errors; the full mesh keeps every triangle; a mesh under 256 triangles and an import with `"generateLods": false` get none; `.meta` importer settings are read (`lodLevels` capped at 6, `optimizeMesh`); a cooked model's meshes read back with their levels. |
| M11-LOD-02 | Unit | Picking a level (`mesh_lod.rs`): farther meshes draw coarser levels, a camera inside the box always the full mesh, no pick scale only the full mesh; levels that save nothing or whose error goes down are dropped when packed. |
| M11-LOD-03 | GPU | A sphere whose coarser level is every other triangle: near it draws in full and far its coarser level, exactly as two separate meshes do, on the CPU path and through the shared list (GPU-culled where the device can); a large LOD bias draws both in full. |
| M11-LOD-04 | Unit | Reordering for the vertex cache, overdraw and fetches keeps every triangle (as positions) and drops vertices no triangle uses; vertices come in the order the full mesh first uses them. |
| M11-LOD-05 | Unit | A script's mesh with `generateLods` goes up at once without levels; a second op before the levels are made wins: only its levels (made on the pool) come up, and the kept data has them. |
| M11-LOD-06 | Unit | A renderer's LOD bias keeps the full mesh farther, a forced level is drawn anywhere; just short of a level's switch the level fades into the next (a fade between 1 and 255), far short or with fades off it doesn't; index entries carry the fade in their top 9 bits. |
| M11-SHD-01 | Unit | Custom shaders (`shader.rs`): a shader's `Properties` give names, kinds and offsets, and values pack by them (missing ones 0, colours and integers in place); a shader may leave every part out; errors name the shader's own file and line; `Properties` over 256 bytes is refused; every `examples/shaders` file compiles. |
| M11-SHD-02 | GPU | A cube drawn with a shader whose surface takes its colour from the material's values and whose vertex moves it 1.5 m gives the picture of a standard green cube placed there, shadow included (at most a few edge pixels apart), and the same through the shared list (GPU-culled where it can be); a broken shader is refused and the one before stays; without its shader the material draws with the standard one. |
| M11-SHD-03 | Unit | The app's shaders (`world_view/shaders.rs`): two materials of one file load it once; the same values aren't sent again; a changed file loads again and its materials are packed again by the new layout; a broken file draws its materials with the standard shader. A material's `shader` and values (`setFloat`, `setVector`, `setColorProperty`; read back with `getFloat`, `getVector`, `hasProperty`) save and load, colours marked as such. |
| M11-SHD-04 | GPU | A custom shader's `lighting` (a two-band toon) replaces the standard model's per-light shading: a sphere the standard model shades in many colours shows at most two. |
| M11-SHD-06 | Unit | A shader graph (properties, a texture, time, a sample, maths, a vertex offset) compiles to WGSL naga takes as a custom shader, with the graph's properties and texture name; an unknown name, an unknown node type, a node feeding itself, an unknown output and a file that isn't a graph are refused with what is wrong; the examples' graph compiles. |
| M11-SHD-07 | Unit (TS) | The editor's Shader Graph model: inputs as names, numbers or lists; nodes added, renamed (readers follow), retyped (shared inputs kept) and removed (readers emptied); unknown inputs listed; the file written round-trips. |
| M11-SHD-05 | GPU, Unit | A custom shader's own texture declared at `@group(1) @binding(10)` is found by name (`texture_names`); unset it samples white, set (`set_material`'s textures, `Material.setTexture`) its colour shows. |
| M11-MAT-01 | Unit | Material assets (`material_assets.rs`): a `.mat` file loads once (`./` or not, the same material) with its values, shader, properties and textures by path (a normal map read as data); written out and read back it gives the same JSON; a changed file sets the same material's values (the rest back to defaults); scenes describe it as `{"src": path}` and load the same material from that; a script's material describes as its values; a missing file is an error. |
| M11-MAT-02 | Unit | `platypus-build`: a `.mat` file the code names brings the shader and texture it names into the build. |
| M11-HDR-01 | GPU | With ACES tonemapping: an HDR pass that keeps the colour leaves the picture exactly as it was; eight times the light before tonemapping rolls off where the same pass after it clips to white (far fewer white pixels) and still brightens; an HDR and a tonemapped pass run in one view, the second greying the first's result. |
| M11-PSO-01 | GPU | A new world renderer has built no pipelines; `warm_up` builds the standard shader's set for the HDR target, once; with a cache folder set, saving writes one non-empty file per GPU where the device has `PIPELINE_CACHE` (none where it hasn't), and a second renderer starts from it and builds the same pipelines. |
| M11-PSO-02 | GPU | With a cache folder set, the renderer's cache is shared with the pipelines its other parts build (bloom, post, culling, fog volumes, skinning) wherever the device has `PIPELINE_CACHE`. |
| M11-SKN-01 | GPU | Two capsules bending on two bones each over a shadow-lit plane: skinned in a compute pass they draw what skinning in the vertex shaders draws (at most 4 pixels apart, shadows included), the same on a second frame; the switch reads back. |
| M11-SKN-02 | GPU | Compute skinning's compact streams (positions, packed shading) draw within 4 pixels of vertex skinning; left to itself the renderer skins on the GPU when a point light's faces and the sun's cascades draw the skinned meshes (within 8 pixels of vertex skinning), and in the vertex shaders with one view and the sun. |
| M11-VAT-01 | GPU | A cube baked in two frames a second apart (1.5 m left, then right) draws at 0 s, 0.5 s and 1 s where a standard cube placed left, in the middle and right draws (at most a few pixels apart, shadow included), the same through the shared list (GPU-culled where it can be); at half speed a second in it is in the middle; id 0 is refused. The bake itself (`vertex_bake.rs`: a model posed by a clip and skinned on the CPU) is checked by eye in `examples/crowd` (key B), its walkers stepping as the Animator ones do. |
| M11-VAT-02 | GPU / unit | Several clips and tangents: a second bake (held 1.5 m right) blended in half way at 0 s, when the first is 1.5 m left, draws where a cube in the middle does; a speed change keeps where the renderer is in its clip (`render_sync` `a_bakes_speed_change_keeps_where_it_is_in_the_clip`: the offset shifts by the time times the speed change); a baked tangent's 24-bit octahedral code comes back within 0.1 degrees. |
| M11-VAT-03 | unit | Bakes kept in files: a `.vat` reads back what was written (with and without tangents; cut short or not a bake is refused); `bakeCached` writes its bake into the game and the next run loads it (a path outside the game is refused); a bake with a file saves in scene files as `{"type":"VertexAnimation","src":..}` and loads back from it, its file's frame rate winning; a plain bake can't be saved. |
| M11-INP-01 | Unit | Input actions: a button action is pressed for one frame, held on later frames, stays pressed while either binding holds, and fires `started`, `performed` and `canceled` once each; half a trigger is not a press. |
| M11-INP-02 | Unit | A vector action reads the binding pushed furthest; a WASD diagonal is unit length; a stick has a radial dead zone; an axis of two keys gives -1 and is canceled when let go. |
| M11-INP-03 | Unit | A map starts off with `"enabled": false`; enabling it makes its actions read; disabling it while held releases the action. |
| M11-INP-04 | Unit | Rebinding moves one part to another control; bad bindings and parts are refused; conflicts name the other actions of the map using a control; overrides save, load over a fresh file, and binding back to the file's control drops them. |
| M11-INP-05 | Unit | An interactive rebind waits for the next press and binds it; Escape cancels and keeps the old control; a part the binding lacks is refused. |
| M11-INP-06 | Unit | Prompt names: `W`, `Space`, `Left Mouse`, `A` / `Cross` / `South` for an Xbox, PlayStation or other pad; a DualSense counts as PlayStation, the keyboard as Xbox. |
| M11-INP-07 | Unit | An actions file round-trips through `toJSON`; a wrong format, an unknown action type and an incomplete binding are refused. |
| M11-INP-08 | Unit | `input::control` reads held keys, mouse buttons and delta, pad buttons and axes; `pressed_controls` lists this frame's presses (keys, mouse, pad buttons) for one frame; the last device is the pad last pressed. |
| M11-IK-01 | Unit | Two-bone IK reaches targets in several directions keeping both bone lengths, bends towards its hint (either side), points straight at an out-of-reach target, and leaves the pose alone at weight 0. |
| M11-IK-02 | Unit | Aim IK points a bone's axis at the target, turning at most its limit. |
| M11-IK-03 | Unit | FABRIK reaches with a four-joint chain keeping link lengths and the root, its joint rotations put each child where it solved, and an out-of-reach target gets a straight chain. |
| M11-IK-04 | Unit | The IK components on a scene: an arm reaches with its elbow towards the hint, a five-joint tail reaches with its root kept, a head turns to look; solving again gives the same pose, weight 0 brings back the pose under the IK, half weight lands between, and a pose an animator sets becomes the one under it. |
| M11-IK-06 | Unit | `FootPlacement`: over a ground with a 0.3 m sloped step, the leg's IK target goes on the step under the animated foot, the ankle `footHeight` over it along the slope's normal and the foot turned with the slope; a foot the animation lifts 0.2 m stays 0.2 m above the step; with no ground in reach the target follows the animated foot. |
| M11-RTG-01 | Unit | Humanoid names match across rig conventions: `mixamorig:LeftUpLeg` / `thigh.L`, `LeftUpperLeg` / `L_Thigh`, `RightForeArm` / `lowerarm_r`, `Hips` / `pelvis`, `Spine1` / `Chest`, `Armature\|Head` / `head`, `LeftToeBase` / `toe.L`; left and right differ; other bones keep their simplified names. |
| M11-RTG-02 | Unit | `AnimationClip.retarget`: a Mixamo-style clip (the left thigh swings 45 degrees, the hips rise 0.2 m) baked for a Blender-style rig twice as tall whose bones are turned 90 degrees at rest: played on it, the thigh turns 45 degrees from its own rest (half way at half time), the hips rise 0.4 m; both skeletons are left as they were; rigs with no bones in common are refused. |
| M11-IK-05 | Unit | FABRIK with joint limits (`ChainIK.maxBend`): five joints reaching low beside the root bend no joint past 45 degrees (free FABRIK folds past 60), keep their lengths and root, still reach a target they can reach curled within the limit (to 2 cm), and 180 is the same as free FABRIK. |
| M11-LOC-01 | Unit | `Localization`: `fr-CA` falls back to `fr`, then to the default `en`, and a missing key shows itself; `{name}` placeholders fill; plurals pick zero / one / other (no zero form in English: other); switching is heard once per change; a language's font is found through the same fallback; a table that isn't one is refused. |
| M11-LOC-02 | Unit | CLDR plural categories: English (and an unknown language) one for exactly 1, French one for 0 to under 2, Japanese always other, Russian / Polish one / few / many by the last digits (11 to 14 many), Czech many for fractions, Arabic zero / one / two / few / many / other, Hebrew two, Lithuanian, Latvian (zero for 11), Romanian (few for 2, other for 20); `plural` in Russian reads 1 монета, 3 монеты, 5 монет, 21 монета and `pluralForm(12)` is many, while English reads 3 coins. |
| M11-LOC-03 | Unit | `Localization.loadFile` reads a table from the game's asset file system (a folder installed as it, as the app does) and its strings work; a missing file returns 0. |
| M11-LOC-04 | Integration | Right-to-left boxes (web-ui `web_ui_dom/tests/direction.rs`): an rtl row starts at the right and `flex-end` is its left, grid columns run from the right, block children sit on the right; a `dir` change on an ancestor lays the children out again both ways; a stylesheet's `direction: rtl` (the restyle path) does too, and a child added later takes the direction it is born into. |
| M11-LOC-05 | Unit | Numbers in each locale's way: US `1,234,567.891`, German `1.234.567,89`, French narrow no-break spaces, Russian no-break spaces, Indian lakhs `12,34,568`, Swiss apostrophes, Spanish grouping only from five digits; no sign on a rounded zero; percentages `26%`, `25,6 %`, `50 %`, Turkish `%50`; an unknown locale writes US English. |
| M11-LOC-06 | Unit | Dates and times in each locale's way: US `12/9/2026`, British `09/12/2026`, Canadian ISO, `Dec 9, 2026`, `Wednesday, December 9, 2026`, German `Mittwoch, 9. Dezember 2026`, French `9 déc. 2026`, Spanish `9 de diciembre de 2026`, Russian and Polish genitive months, Japanese and Chinese `年月日`, Korean `26. 12. 9.`; `3:05 PM` against `15:05`, Korean `오후 3:05`, midnight as `12:05 AM` and `0:05`. |
| M11-TL-01 | Unit | A `Timeline` moves an object along its keys (a quarter of the way at a quarter of the time), switches a prop on and off in its window, fires its events in order and `onFinished` at the end; scrubbing back puts things where the time says without firing; looping wraps and fires the events it passes again. |
| M11-TL-02 | Unit | A clip track poses an object over its span at its speed (half way at the middle, its end held at the end), a state track switches the object's `Animator` at its moment, a named event reaches its `onEvent` handler; scrubbing poses with the clip but switches no state and fires nothing. |
| M11-TL-03 | Unit | A blended object starts where gameplay left it, is half way into its keys half way through the blend in, follows its keys between, and is handed back where it started at the end; without a blend the keys take it at once. |
| M11-TL-04 | Unit | A `.timeline` file finds objects by name and by a path from a root (a shared name), plays at its speed with Euler rotation keys, clip, state and named-event tracks; tracks whose object or clip is missing are left out; saved and loaded again it writes the same text; text that isn't JSON gives an empty timeline. |
| M11-TL-05 | Unit (TS) | The editor's Timeline model keeps keys in time order, names no object on events, measures the timeline by its last key unless a duration is set, sets and removes blends, and round-trips a file (Euler and quaternion rotation keys, eases, clips, sounds, blends), leaving unknown tracks out. |
| M11-CAM-01 | Unit | A `CameraBrain` takes the highest-priority live `VirtualCamera`'s shot at once (looking at its target), blends position and field of view half way at half the blend time when another shot takes over, hands back when that shot's object is switched off, and a shake moves it off its shot then settles. |
| M11-CAM-02 | Unit | A `VirtualCamera` on a dolly track (`setTrack`) sits `trackPosition` along it (a quarter of a straight 10 m track: 2.5 m), with `autoDolly` keeps level with its target as it walks, moves with a `trackContainer`, and after `clearTrack` follows at its offset again. |
| M11-CAM-03 | Unit | Framing: a shot with `screenPosition` (0.25, 0.6) frames its `lookAt` there (to a thousandth on a 16:9 screen); with a `deadZone` of a fifth of the screen the target moving inside it doesn't turn the camera, and past it the camera turns to frame it again. |
| M11-CAM-04 | Unit | A 2D confiner: a `BoxCollider2D` 10 m wide on `confiner2D` keeps a camera that would stand 20 m off within 5 m of its middle. |
| M11-CAM-05 | Unit | Blends per pair of shots: `setBlend(a, b, 0)` makes the cut from a to b hard where `blendTime` is a second; the cut back, with no pair set, blends as usual. |
| M11-CAM-06 | Unit | A shot's dolly track saves with it (`track` as the `Spline` it rides) and loads back onto a copy. |
| M11-BT-01 | Compiled | A guard's selector patrols, chases while its condition holds, searches for a while once it fails (the chase interrupted), then patrols, and chases again. |
| M11-BT-02 | Compiled | A sequence resumes its running child (a `wait` running for its time), fails and starts over when a condition after it fails, and succeeds once all its children have. |
| M11-BT-03 | Compiled | `repeat(3)` runs, runs, succeeds; `invert` turns a failure into success; a 0.5 s `cooldown` lets two shots through in a second; `parallel` needing one succeeds while needing all still runs. |
| M11-BT-04 | Compiled | A utility brain picks the best score, keeps the current action over a near tie (stickiness), calls enter / exit as it switches, and the response curves give their values. |
| M11-BT-05 | Compiled | The debug view: `describe()` lists every node indented by depth with its name or kind and what it said in the tree's last tick; an unseen player leaves chase idle and patrol running, a seen one runs chase and leaves patrol idle; `debugLines()` gives depth and kind. |
| M11-PER-01 | Unit | `Perception.canSee`: a guard looking down -z sees a player in front within range, not one behind it, beside it outside its cone, too far, or behind a wall; `inCone` leaves the walls out. |
| M11-WAIT-01 | Unit | `Time.nextFrame` resolves as the next frame starts, `waitRealtime` on real time while the game is paused, and `wait` only once enough game time has passed (held at time scale 0). |
| M11-BUS-01 | Unit | `EventBus`: listeners of a name hear its events with the data, a `once` listener hears one, `off` stops a listener (false the second time), other names aren't heard, and `sent` counts emits. |
| M11-POL-01 | Unit | `Pool`: prewarmed copies wait switched off, `get` hands them out switched on, a new copy when none wait, a released copy comes back first (released twice: false), a destroyed waiting copy is skipped, and an object not from a pool can't be released. |
| M11-TWN-01 | Unit | Every easing curve starts at 0 and ends at 1; in-curves lag and out-curves lead at the half way mark, in-out is half way there, and back overshoots. |
| M11-TWN-02 | Unit | A move tween starts from where its object is when its delay ends (moved during the delay), is half way at half time, lands on the target and calls `onComplete`; a value tween looping twice back and forth reports 5, 10, 5, 0; an unscaled tween plays at time scale 0; a destroyed object's tween ends. |
| M11-TWN-03 | Unit | A tween's `duration` is one play times its loops (Infinity when looping for ever), its delay not counted, and `delaySeconds` gives the delay; both read 0 once it is gone. (`TweenSequence`, built on them, compiles in `examples/tweens`.) |
| M11-RAG-01 | Unit | `Ragdoll.build` on a four-bone chain makes three bodies (the tip none); kinematic, it stays put; limp, the leaning chain falls onto the floor with its joints keeping the bones together; restore puts the bones back and keeps them there; remove takes it apart. |
| M11-RAG-02 | Unit | Joint frames along the bone: a ragdoll's `CharacterJoint`s twist about their bone's length (`twistAxis`); spun about the bone, the middle bone stops near its 10 degree twist limit (61 degrees without the frame); spun across it, it swings past 25 degrees. |
| M11-RAG-03 | Unit | `Ragdoll.blendToAnimation`: a fallen ragdoll stops where it lies (kinematic) and blends, eased, to the pose the animator writes each frame: it starts where it lay, is half way up mid-blend, reaches the animated pose at the end and stays. |
| M11-VEH-01 | Unit | A `Vehicle` of four sprung wheels under an 800 kg box settles with every wheel on the floor, drives forward (-z) on its back wheels' engine force, turns left with its front wheels steered, and slows when it brakes. |
| M11-VEH-02 | Unit | Anti-roll bars and side slip: a tall 900 kg car that parked long enough to fall asleep still drives off; in a hard turn at speed it rolls over without bars and stays flatter (under 70% of the lean) with one on each axle; its tyres report sliding sideways in the turn and barely when driving straight; a bar to a wheel it hasn't is refused. |
| M11-PHY-01 | Unit | A concave mesh collider on a moving body is a convex decomposition: a U-shaped trough made static and then given a Rigidbody stands on the floor, and a ball dropped into it settles on the trough's floor inside the hollow, not on a lid across the rim. |
| M11-PHY-02 | Unit | `Rigidbody.centerOfMass`: a tall box tipped 20 degrees falls over with its centre in the middle and rights itself with one set near its base; the property reads back what was set (also after stepping), and `resetCenterOfMass` returns it to the middle. |
| M11-DYN-01 | Unit | A limiter at -6 dB holds a 0.75 signal on a bus with effects to 0.501 from the first block (about 3.5 dB of reduction reported), lets go when removed; the master has one; a bus without effects or a missing bus is an error. |
| M11-DYN-02 | Unit | A compressor at -18 dB, 4:1 turns a -6 dB signal into -15 dB (9 dB reported), makeup adds 6 dB back, and a ratio of 1 is off. |
| M11-DYN-03 | Unit | A -6 dB limiter looking 5 ms ahead: the track is 40 frames (5 ms at 8 kHz) late, never past the ceiling and at it on the loud part, already turned down on the frame before it, sloping down over the window, and untouched before it; without lookahead the quiet part is untouched up to the peak. |
| M11-DYN-04 | Unit | Ducking: music on one bus dips 12 dB (meter under -11 dB) while dialogue on another is over -30 dB, and comes back after the dialogue ends; a source bus without the full chain is refused. |
| M11-MUS-01 | Unit | A music player's first section starts at once with the clock; a section asked for mid-bar starts on the next bar (the old one playing until then), five beats in; stems' levels change by name; stopping silences it while the clock counts on; stems never report as ended; removing it stops the clock. |
| M11-MUS-02 | Unit | `Music`: create, stems loaded once each (streamed), `play` defaults to the bar, a level set with `setStemVolume` carries into the next section's stem of that name, an unknown section changes nothing; `onBeat` hears every whole beat and `onBar` each bar start as the host reports beats; `stop` defaults to now; a removed player is forgotten. |
| M11-MUS-03 | Unit | A stinger asked for at beat 1 waits for the next bar (silent until then), plays on it, plays once, and is quiet after its end; `Music.stinger` queues its command with the beat as the default. |
| M11-MUS-04 | Unit | A stem looping over one bar (0.4 s at 600 bpm) of a 0.5 s file is back at its start after the bar, leaving out the file's last 0.1 s; the same file looping whole plays that tail first; `addStem`'s `bars` reach the play command. |
| M11-MUS-05 | Unit | Paused music is silent and its clock holds its beat (still reported); resumed, it sounds again and the clock counts on; `Music.pause` / `resume` queue their commands and `paused` follows. |
| M11-MUS-06 | Unit | A transition segment (a one-bar fill) asked for mid-bar: the old section plays to the bar, the fill alone for its bar, then the new section. |
| M11-MUS-07 | Unit | A tempo change asked for at beat 1 waits for the bar (the old tempo until then) and the beats count at twice the speed after it. |
| M11-MUS-08 | Unit | A published beat is carried forward by the time since it was published (10 ms at 120 bpm is 0.02 beats), not at all when just published, and at most 50 ms worth when the clock stalls. |
| M11-MUS-09 | Unit | `Music.addTransition`: the first section has none, calm to fight goes through its riser (with its bars), back again has none, any section to the boss through the `*` gong, a section into itself none; `setTempo` sends its tempo and boundary and `bpm` follows. |
| M11-CRS-01 | Unit | `crashReports.url` counts only as an object's `http:` / `https:` URL (trimmed), and is written back by `to_json`. |
| M11-CRS-02 | Unit | Without a URL the crash dialog's source has an empty `UPLOAD_URL` and a stub `sendReport` that says it could not send, and it compiles and runs. |
| M11-CRS-03 | Unit | With a URL, the dialog's `sendReport` posts `{ game, reason, report }` as JSON to it (a local server) and reports success. |
| M11-STM-01 | Unit | Leaderboards over `MemoryBackend`: an upload answers on the next pump with its rank (second behind a rival), `keepBest` keeps the better score, a forced upload takes first place; global, around-the-player and friends downloads give ranks, scores, ids and names; a missing board rejects, and without Steam the promise rejects at once. |
| M11-STM-02 | Unit | Steam Cloud over `MemoryBackend`: write, exists, read, the file list with sizes, delete (twice: the second fails); without Steam it is off and writes fail. |
| M11-STM-03 | Unit | Steam's leaderboard results (find, upload, download, an entry) decode with the platform's struct layout (`pack(8)` on Windows, `pack(4)` elsewhere); a board not found and a score not taken are errors. |
| M11-AO-01 | Golden | `ambientOcclusion` only darkens, clearly along a crate's base and under the balls standing on the floor, and leaves the sky and the open floor as they were. |
| M11-AO-02 | GPU | Ambient-only occlusion (the effect's default `ambient_only`): worked out at half resolution from a depth pass of its own and applied to the ambient light and reflections only; lit by ambient light alone, contacts darken (some by 7% or more), nothing brightens, the sky and open floor stay; with a sun as well it takes away less than the pass over the whole picture does. (`M11-AO-01` keeps the old pass with `ambient_only` 0.) |
| M11-GRS-02 | Unit | `Terrain.grassMask(layer, threshold)`: a `keep` for `Grass` that allows grass where the layer is painted and not where it isn't (in `M11-TER-05`). |
| M11-DCL-01 | Unit | The decal atlas's 256-pixel slots tile its 2048 square without overlapping (a texel's gap in uv), and the uniform is 16 bytes plus 112 a decal. |
| M11-DCL-02 | Golden | A colour decal paints the floor inside its box and the top of a block standing in it, not the block's front (turned 90 degrees away) nor the floor outside; a textured one shows its image the right way round (left, right, top). |
| M11-DCL-03 | Unit | A script's `Decal` reaches every view as a box: the object's matrix times its size, opacity in the colour's alpha, its angle fade; a decal on an inactive object is left out. |
| M11-DCL-04 | GPU | Normal maps go to their own (linear) atlas, not the colour one; each view gets its own decal list. |
| M11-DCL-05 | Unit | A view keeps its 64 decals of highest `priority` and draws them lowest first (equal priorities in the order given): with ten too many, the ten lowest go. |
| M11-DCL-06 | Unit | Decal tile masks: two words per screen tile; a decal at the centre marks the centre tile, one off screen none, decal 40 a bit of the second word; the corner tile is empty; the tile buffer holds offsets, light indices, then masks. |
| M11-DCL-07 | Unit | Each camera draws the decals on its layers: decals on layer 0 and layer 5 cubes, a camera without layer 5 gets one, a camera with every layer both. |
| M11-DCL-08 | GPU | A normal-only decal (`paintColor` off) tilted towards +x darkens the floor under a light from above without changing its colour, nothing outside; of two overlapping decals the higher priority is on top whichever comes first; twenty decals (tiled, nineteen far off) paint the same pixels as the one near decal alone. |
| M11-COOKIE-01 | Golden | A spot light through a half white, half black cookie lights one side of its pool and leaves the other at the ambient light (without the cookie both sides match); a directional light's cookie lays metre stripes across the floor that repeat every metre. |
| M11-COOKIE-02 | GPU | A point light's cube cookie (six faces three across, two down) with its down face black leaves the floor under it at the ambient light while the floor to its side is lit as without a cookie; a sun's striped cookie scrolling 0.5 m a second has moved half a repeat after a second. |
| M11-COOKIE-03 | GPU | A cookie shapes the light shafts in fog: a spot light's beam through fog is even without one, and with a half-black cookie one half of the shaft in the air is dark (the same pixels are equal when the fog ignores the cookie). |
| M11-WAT-01 | Unit | The engine's own shaders (`builtin:water`) are found by their path (a game file or an unknown name is not), compile, and give their properties (water: deep, shallow, foam, waves, look; terrain: sand, grass, rock, snow, levels, detail; grass: root, tip, wind, fade, push0..push3). |
| M11-WAT-02 | GPU | Water over the scene behind it (`scene_grab.rs`): over a red floor rising to the shore, the shallow floor shows through red and the deep water hides it in its own colour; clearer water (`optics.x` lower) shows the deep floor more; shore foam whitens the water where 0.15 m of it covers the floor, not out deep; with MSAA the grab reads the multisampled depth and gives the same picture (within 6). The water shader names its `scene` texture (binding 11), and its properties end with `optics`. |
| M11-TER-02 | Unit | A heightmap image (8-bit grey PNG) becomes grid heights from 0 to 1: points on pixels take them exactly, points between blend them; not an image is refused. |
| M11-TER-03 | Unit | `MeshCollider.setHeightfield`: a box dropped on a heightfield rising along +x (heights row by row along z, each across x) rests a quarter metre off the slope along its normal; the heightfield saves and loads with the collider. |
| M11-TER-04 | GPU | The terrain shader with painted layers: a floor whose splat map is all layer 2 draws in that layer's tint where the height bands draw grass; its properties end with `layers` and `tiling` and it names its `splat` texture. |
| M11-TER-05 | Unit | The terrain facade from a compiled game: `sculpt` raises and lowers by the strength in the middle with a falloff to the edge, flattens and smooths; `setHole` cuts a cell; `useLayers` starts all grass and `paint` brushes a layer on with the weights still adding to 1; `toJson` / `fromJson` keep heights, holes and paint; 64 cells make 2 x 2 chunks of three LOD levels. |
| M11-TER-06 | Unit | The editor's Terrain panel model: ten brushes (four sculpts, four layers, holes cut and filled), map cells centred across the terrain, brush footprints in grid cells clamped to it, heights shown dark low and light high. |
| M11-PRIM-01 | Unit | `createPrimitive` gives each primitive Unity's collider: a box for the cube, a sphere, a capsule for the capsule and the cylinder, a mesh of four corners for the plane and one for the quad; with a collider hook set, the hook is called instead. |
| M11-AREA-01 | Golden | A long, thin area light facing down lights the floor under it, further along its length than across it, and nothing behind it (a slab above its plane). Its diffuse light is now the rectangle's exact form factor (golden re-blessed). |
| M11-AREA-02 | GPU | An area light casts shadows (a 150 degree map from its centre): a block beside the panel darkens the floor behind it, the open floor stays. |
| M11-AREA-03 | GPU | A tube light lights the floor under it, more along its length than across, the same whichever way its object faces (all round); a disc light lights a round pool under it and nothing above its plane. |
| M11-MOD-01 | Unit | `Mods`: scripts see the host's list (names, versions, on or off), turning one on or off shows at once and reaches the host as a request, an unknown id is refused, an added folder is a request. |
| M11-MOD-02 | Unit | Mod folders over a game's files: an enabled mod's file is read instead of the game's, the rest from the game; a disabled one (the saved list) is left out; turned on, a later mod wins and adds files, and the choice is saved; both off, the game's own again; no requests, no new file system. |
| M11-STM-04 | Unit | `Steam.workshopItems()` lists the subscribed items with ids as strings, their install folders and whether they are installed or downloading; without Steam, none. |
| M11-MOD-03 | Integration | Script mods: with `scriptMods` on, an enabled mod's script is compiled beside the game, its class joins the game's (`Game`, `Spinner`), its starting object appears and its component moves it each frame, its status reads `running`; a mod calling `Steam` doesn't compile in the sandbox and is left out with the reason; a script path out of the mod's folder is refused; a game without `scriptMods` runs none (`not allowed`). |
| M11-MOD-04 | Unit | The sandbox's manifests leave out `Editor`, `Steam`, `Mods` and every web API, and keep the engine (`Scene`, `Vector3`, `Time`, `Physics`, `Ui`). |
| M11-STM-05 | Unit | Leaderboard details and files: a score sent with details downloads with them (whole numbers); cloud bytes come back as they were; a cloud file attached to the player's entry is named in the entry's `file` and another player downloads its text; attaching a missing file or downloading no file rejects. |
| M11-STM-06 | Unit | Workshop: a new item is published (an id, no agreement needed), an update by its author changes what it is given and keeps the rest, nothing is uploading after; another player can't update it but subscribes from the game and sees it among their items (its folder), unsubscribes, and an unknown item rejects. |
| M11-STM-07 | Unit | Steam's Workshop and shared-file results decode with the platform's layout: a made item (id, agreement flag), a submitted update, a shared file's handle (the invalid handle refused), a downloaded file's size, and an entry's details count and attached file (none for the invalid handle). |
| M11-SPR-01 | Unit | A `SpriteAnimator` on a 4 x 2 sheet shows its cells in reading order (top row first) as time passes, loops back to the first, and `play(5, 3)` without looping stops on the last cell and stops playing. |
| M11-SPR-02 | Unit | Named flipbook clips: `addClip` / `playClip` (an unknown name refused), `clip` names the one playing; a frame event of the walk's cell 2 fires once when a long frame passes cells 1 and 2, not again while it stays, again round the loop; an any-clip event fires for every clip's cell 0, a clip's own not for another clip; clips save and load with the component. |
| M11-INP-09 | Unit | Interactions: a hold performs after its duration and is canceled when let go (early: canceled without performing); a tap performs on a quick release and is canceled when held too long; a double tap performs on the second release and is canceled when the gap runs out; press performs on the way down. |
| M11-INP-10 | Unit | A chord binding reads only while its modifier (either of its alternatives) is held; a hold action performs once after its time and is released on let-go; the file keeps modifiers and the interaction. |
| M11-INP-11 | Unit | A `flick` vector action performs on a quick push from rest past its threshold (once until back at rest) and cancels on a slow lean; a value action with `hold` performs after its time past half way, its value still reading; the file keeps the flick. |
| M11-INP-12 | Unit | An interactive rebind with modifiers waits past a lone Ctrl, records the chord held with the key (`Ctrl+R` as its prompt); Ctrl+R then performs it while a plain R binding steps aside; the chord is kept by `saveOverrides` and cleared with `setBindingModifiers([])`. |
