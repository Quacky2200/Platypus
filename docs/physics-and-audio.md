# Physics and audio (M4)

Crates and packages: [platypus_physics](../crates/platypus_physics/src/lib.rs) (rapier3d 0.36),
[platypus_audio](../crates/platypus_audio/src/lib.rs) (kira 0.12), the native script API of physics
(`platypus_physics_api`: `Physics`, `Body`, `Collider`, `RaycastHit`) and of audio (`platypus_engine_api`), and the wiring in
[platypus_app](../crates/platypus_app/src/main.rs). [physics_sync.rs](../crates/platypus_app/src/physics_sync.rs) ties bodies to GameObjects. Demos:
[examples/physics](../examples/physics/src/main.tsx) (handles), [examples/world](../examples/world/src/main.tsx)
and [examples/platformer](../examples/platformer/src/main.tsx) (components).

> **QuickJS removal (2026-10-28).** The script side described below (`physics.ts`, `audio.ts`, the component
> files, `__platypus_op("physics.*" / "audio.*" / "cloth.*")`, the `__platypus_physics` / `__platypus_audio` calls
> into JS and `apply_script_output`) was deleted. Compiled games call the native API directly; the Rust crates,
> the op names (still the vocabulary of `Physics::apply` and `Mixer::apply`), the batch layout, the per-tick
> order, the cloth solver and the offline mixer are unchanged. Read the "Ops", "Per fixed tick", "Batch format"
> and "TypeScript API" sections as the design of those layers, not as a description of a QuickJS call path. The
> TypeScript API itself is declared in `types/platypus.d.ts` (`platypus-build types`).

## Ops and IDs

Both follow the core rule: Rust owns the world, scripts own behaviour. Scripts never hold rapier or
kira handles. They use numeric IDs (chosen by the script side or the native API), so creating a body or
sound needs no round trip.

Physics and audio operations are named by prefix (`physics.<name>`, `audio.<name>`): `physics.*` goes to
`Physics::apply(name, args)`. A bad op (unknown name, wrong arguments, unknown ID) returns an
`Err`; the app logs a warning and carries on.

Physics ops: `gravity`, `timestep`, `body`, `collider`, `removeBody`, `removeCollider`, `set`
(`position`, `rotation`, `velocity`, `angularVelocity`, ...), `force` (`force`, `impulse`,
`torque`, `torqueImpulse`, `impulseAt`), `clearForces`, `character`, `move`, `raycast`, `colliderSet`
(`friction`, `restitution`, `sensor`, `offset`), `joint`, `removeJoint` and `attach`.
`set` also takes `targetRotation`, `enabled`, `kind` (change the body type), `mass`, `gravityScale`,
`linearDamping`, `angularDamping`, `ccd`, `constraints` (six bools: translations then rotations
allowed), `sleep` and `wake`. A movement axis locked together with both turns across it (a body
kept in a plane, as every Rigidbody2D is) isn't locked in rapier: rapier 0.36's 3D friction solve
would drop all friction for it (`docs/upstream/rapier-plane-locked-friction/`). `set_constraints`
leaves that axis free and `hold_pins` puts it back, with no speed along it, before and after each
step; `position` moves where it's held. Colliders are boxes, balls, capsules, cylinders, convex hulls and
triangle meshes (`mesh`, static geometry). A collider whose shape is `renderMesh` is rewritten by the
app into a `mesh` or `convex` one from a render mesh's data
([assets-and-models.md](assets-and-models.md#materials-and-meshes)).

`attach` is not a physics op: `Attachments::op` handles `attach` and notes `removeBody`, and only the other ops reach
`Physics::apply`.

Audio ops: `load`, `play`, `set` (`volume`, `rate`, `pan`), `pause`, `resume`, `stop`, `seek`,
`unload`, `bus`, `emitter`, `trackVolume`, `trackPause`, `trackResume`, `emitterPosition`,
`removeTrack`, `listener`. Volumes cross as linear gains and are converted to decibels in Rust.

## Per fixed tick

`App::tick` runs fixed 60 Hz ticks (`TICK`, max 5 per frame; see [scripting.md](scripting.md)). Each tick:

```
1. ComponentHost::fixed_update   component onFixedUpdate code queues commits and ops
2. apply_script_output()         commits -> UiTree, then ops (physics.*, audio.*, ...) in order
3. step_physics()                Attachments::step: bodies follow objects scripts moved, Physics::step,
                                 take_batch, objects follow the bodies that moved;
                                 then __platypus_physics(...) if the game has it
```

So what a component asks for in a tick is applied before that tick's step. Collision handlers
run inside step 3 and may queue more ops; those apply on the **next** tick. After the tick loop
the frame runs timers, `apply_script_output()` again, then `update_audio`, which calls
`Mixer::advance(elapsed)` and `poll()` and sends ended playbacks to `__platypus_audio(ended)`.

`physics_events` and `audio_events` are probed once at startup
(`typeof __platypus_physics === 'function'`, same for `__platypus_audio`). A game that never imports the
APIs gets no calls. An empty batch is not sent.

## Batch format

`Physics::take_batch` returns a `Batch` (moved bodies, contacts, ray answers, characters).
`Batch::to_args` turns it into four **flat number arrays**, so one tick crosses the boundary as
four arrays rather than many objects: `__platypus_physics(moved, contacts, rays, characters)`.

| Array | Stride | Fields per entry |
|---|---|---|
| `moved` | 14 | `id, px, py, pz, qx, qy, qz, qw, vx, vy, vz, wx, wy, wz` (`w` is angular velocity, rad/s) |
| `contacts` | 5 | `started (1/0), a, b, sensor (1/0), speed` |
| `rays` | 6 | `query, collider (-1 for a miss), distance, nx, ny, nz` |
| `characters` | 2 | `id, grounded (1/0)` |

- `speed` is the relative speed (m/s) of the two colliders going into the contact (rapier's events
  fire before the solver). It is 0 when the contact ends. Sensor overlaps also produce contacts.
- Raycasts queued with `physics.raycast` are answered in the batch after the step, so the
  promise resolves one tick later.
- `__platypus_audio(ended)` receives an array of playback IDs.

## TypeScript API

The names below are the engine's globals (declared in the generated `types/platypus.d.ts`; the old
`@platypus/engine` package is deleted). IDs and ops are hidden behind small handle classes.

```ts
physics.addCollider({ shape: { box: { x: 10, y: 0.5, z: 2 } }, position: { x: 0, y: -0.5, z: 0 } });
const body = physics.createBody({ position: { x: 0, y: 5, z: 0 } }); // dynamic by default
body.addCollider({ shape: { ball: 0.5 }, restitution: 0.5 });
body.onCollisionStart = (e) => {
  if (!e.sensor && e.speed > 1) audio.play("assets/thud.wav", { volume: e.speed / 8 });
};
// Updated after each tick that moved the body:
console.log(body.position, body.rotation, body.velocity);
```

Physics:

- `physics.createBody({ kind, position, rotation, velocity, gravityScale, linearDamping,
  angularDamping, ccd, lockRotations })`. `kind` is `dynamic`, `fixed` or `kinematic`.
  `physics.addCollider` with no body makes static world geometry.
- The handle classes are `PhysicsBody` and `PhysicsCollider` (the names `Rigidbody` and `Collider` now
  belong to the components below). `PhysicsBody`: `addCollider`, `setPosition`, `setRotation`, `setVelocity`, `setAngularVelocity`,
  `moveTo` (kinematic), `applyImpulse`, `applyTorqueImpulse`, `addForce`, `addTorque`,
  `clearForces`, `setEnabled`, `remove`, plus `applyImpulseAtPoint`, `setKind`, `setMass`,
  `setGravityScale`, `setDamping`, `setCcd`, `setAllowedAxes`, `sleep`, `wakeUp`, `attachTo(objectId)`,
  and `position`/`rotation`/`velocity`/`angularVelocity` from the last batch.
  Callbacks: `onCollisionStart`, `onCollisionEnd` get a `CollisionEvent`
  (`collider`, `other`, `sensor`, `speed`).
- `PhysicsCollider` options: `shape`, `position`, `rotation`, `friction` (0.5), `restitution` (0),
  `density` (1), `sensor`. `setFriction`, `setRestitution`, `setSensor` and `setOffset` change it later.
  A shape can also be `{ renderMesh: { mesh, convex, scale } }`. Shape `"heightfield"` takes the heights row by
  row along z as `dims` and option 5 `[columns, rows, width, length]` (cells and metres, centred); script
  `MeshCollider.setHeightfield` makes it (terrain).
- `physics.createJoint(kind, a, b | null, anchorA, anchorB, params)` returns a `PhysicsJoint`
  (`remove()`); kinds are `fixed`, `ball`, `hinge`, `spring` and `rope`.
- `physics.setGravity(v)`, `physics.body(id)`.
- `physics.raycast(origin, direction, maxDistance = 1000)` returns a `Promise<RayHit | null>`
  (`collider`, `distance`, `point`, `normal`).
- Characters: `body.makeCharacter({ maxSlope, snapToGround, stepHeight })` on a kinematic body
  with a capsule, then `body.move(delta)` each tick (moves in one tick add up). Include a small
  downward pull; `grounded` updates after the tick.

Audio (volumes are linear gains, times are seconds; fades are an optional last argument):

```ts
const music = audio.load("assets/music.ogg", { stream: true }).play({ loop: true, fadeIn: 2 });
const sfx = audio.createBus({ volume: 0.8 });
const lamp = audio.createEmitter({ x: 3, y: 1, z: 0 }, { minDistance: 1, maxDistance: 30 });
audio.play("assets/hum.wav", { on: lamp });
audio.setListener(player.position, player.rotation); // emitters pan and fade from here
music.setVolume(0.2, 1.5);
```

- `audio.load(src, { stream })` returns a `Sound` (`play`, `unload`). `audio.play(src, options)`
  loads (cached) and plays in one call. `PlayOptions`: `volume`, `rate`, `pan`, `loop`, `fadeIn`,
  `start`, `on` (a `Bus` or `Emitter`).
- `Playback`: `setVolume`, `setRate`, `setPan`, `pause`, `resume`, `stop`, `seek`.
- `Bus` (`audio.createBus({ volume, parent })`): `setVolume`, `pause`, `resume`, `remove`.
- `Emitter` (`audio.createEmitter(position, { minDistance, maxDistance, bus })`): `setPosition`,
  `setVolume`, `remove`.
- `audio.setListener(position, rotation)`, `audio.setMasterVolume(volume, fade)`.

`audio.load` sends `audio.load id src stream`. `load_sound` in `main.rs` reads the file through the
asset file system (`platypus_core::read_asset`: packs or the game folder, relative paths, no `..`) or decodes a `data:` URL.
A static (non-streamed) clip is read and decoded on the worker pool (`platypus_jobs::Background`, `Mixer::load_background`,
`platypus_audio/src/decode.rs`), not on the game thread. Ops that need a clip still decoding wait in order: its `play`, then
`set` / `pause` / `resume` / `stop` / `seek` on that playback. They run when the clip arrives, in `Audio::poll`, which the app
calls each frame with `Mixer::take_loaded()`. A clip that fails to read or decode, or is unloaded while decoding, ends its waiting
playbacks, so scripts get `ended`. Each `audio.load` is a `sound:<id>` key in the load counter (`Assets.pending`), ended when the
host has the clip ready (`sound_loaded` in `platypus_engine_api::audio`).

`stream: true` decodes while playing and is read in windows (`Vfs::open_range` -> `Mixer::load_stream`), never whole. Streamed
sounds, hot reloads of sound files and screenshot, bench and headless runs (`world_view::loads::blocking()`) still load in turn,
through `Mixer::load`.

## Components on GameObjects (M5.a2)

Scripts normally use components rather than the handles above. They were built on the handles in TypeScript (deleted); the native API of
`platypus_physics_api` / `platypus_engine_api` replaces them, and the physics layer itself only knows about bodies and
the `attach` link.

**One body per object.** `physicsFor(go)` makes a `fixed` body at the object's pose the first time any
physics component needs it and sends `physics.attach body object`. `Rigidbody` switches that body to
`dynamic` (or `kinematic`); colliders become `PhysicsCollider`s on it, with the object's scale applied
when added (changing the scale later does not resize them). An object with colliders and no Rigidbody
is static. `releasePhysics` removes the body when nothing on the object needs it.

**Sync both ways** ([physics_sync.rs](../crates/platypus_app/src/physics_sync.rs)). `Attachments` keeps
`body <-> object` maps. In `Attachments::step`:

1. `ScriptScene::take_script_moved` lists the objects scripts moved or re-parented since the last step
   (and everything under them). Each attached one gets `Physics::set_pose` from its world transform: a
   kinematic body travels there over the step (pushing things on the way), others teleport and keep
   their velocity, like setting a Unity transform.
2. `Physics::step`, then `take_batch`.
3. For each moved body in the batch, `ScriptScene::set_world_from_engine` moves its object, which feeds
   the scene move batch to scripts (see [scene-and-objects.md](scene-and-objects.md#the-move-batch)).

The result is returned so `step_physics` can still call `__platypus_physics`.

**Components.**

- `Rigidbody`: `mass`, `drag`, `angularDrag`, `useGravity`, `isKinematic`, `constraints`
  (`RigidbodyConstraints` flags), `collisionDetection` (`continuous` turns CCD on), `velocity`,
  `angularVelocity`, `addForce(force, ForceMode)` (`Force`, `Acceleration`, `Impulse`,
  `VelocityChange`), `addTorque`, `addForceAtPosition`, `addExplosionForce`, `movePosition`,
  `moveRotation`, `sleep`, `wakeUp`. Setters send `physics.set` ops.
- `BoxCollider`, `SphereCollider`, `CapsuleCollider` (`size`/`radius`/`height`, `center`), `MeshCollider`
  (`points` and `indices`, or `sharedMesh` for a render mesh; `convex` makes a hull, which can move
  with a Rigidbody), all with `isTrigger` and a `PhysicsMaterial` (`friction`, `restitution`). Changes
  send `physics.colliderSet` or rebuild the collider. A non-convex mesh collider on a dynamic body (or on one turned dynamic
  later) becomes a V-HACD convex decomposition (`platypus_physics/src/mass.rs`), made once per mesh and cached.
- `Rigidbody.centerOfMass` (body space) / `resetCenterOfMass()`: unset, the mass is centred as the colliders give it. Set, each
  collider's own centre is shifted so the sum lands there; this is redone after mass and collider changes, and saved with the scene.
- `CharacterController`: a capsule on a kinematic body (`radius`, `height`, `slopeLimit`, `stepOffset`)
  moved with `move(motion)` or `simpleMove(speed)` (which adds gravity). `isGrounded` and `velocity`
  come from the last step. It is a handle-level character underneath (`makeCharacter`).
- Joints (`Joint` subclasses): `FixedJoint`, `CharacterJoint` (ball and socket; `swingLimit` and
  `twistLimit` in degrees, 0 = free, saved in scene files and shown in the Inspector: the `ball` joint
  op takes `[swing, twist]`, swing limits the angular y and z axes and twist the x axis of the bodies'
  local frames, through rapier's `SphericalJointBuilder::limits`), `HingeJoint` (axis,
  limits, motor), `SpringJoint` (rest length, stiffness, damping) and `RopeJoint` (max distance). Each
  joins the object's Rigidbody to `connectedBody`, or to the world when it is null. `anchor` is in the
  object's space; `connectedAnchor` is worked out from where the bodies are unless
  `autoConfigureConnectedAnchor` is off. They are made in `onStart` and send `physics.joint`. In Rust
  `add_joint` builds a rapier impulse joint with `contacts_enabled(false)`, so joined bodies do not
  collide with each other. A joint to the world hangs from `world_anchor`, a fixed body made when first
  needed.
  `CharacterJoint.twistAxis` (in the object's space, saved; zero = local x as before) turns the ball joint's frames so twist runs
  along the axis and swing across it, with the two frames at rest relative to each other.
- `Rope`: a chain of capsule segments (each a GameObject with a CapsuleCollider and Rigidbody)
  joined by ball joints, from this object to an optional `end` Rigidbody. By default it's drawn as
  one smooth tube: a `LineRenderer` on its own object, given the links'
  joint points each `onPreRender`. It rebuilds a script `Mesh` (Catmull-Rom smoothed path, rings
  carried along by parallel transport so they don't twist) only when the points change.
  `renderMode: "segments"` draws each link as a capsule instead.

**Callbacks.** The handle layer calls every function in `contactListeners` for each contact. The
component layer's listener looks both colliders up in `colliderOwners` and calls these on every
component of both objects: `onCollisionEnter(collision)`/`onCollisionExit` (a `Collision` with
`gameObject`, `collider`, `rigidbody`, `relativeSpeed`) and, for sensor contacts,
`onTriggerEnter(other)`/`onTriggerExit`. 2D colliders get the `...2D` versions instead (Unity keeps
them apart). A throwing listener is logged and the others still run.

### 2D physics

The 2D API has `Rigidbody2D` (`bodyType` dynamic, kinematic or
static; `mass`, `gravityScale`, `drag`, `freezeRotation`, `velocity`, `addForce(ForceMode2D)`),
`BoxCollider2D`, `CircleCollider2D`, `CapsuleCollider2D`, `PolygonCollider2D` and `EdgeCollider2D`, with
`Vector2` APIs and angles in degrees about z.

There is no separate 2D world. 2D runs in the **same rapier world**: a Rigidbody2D's body can only move
in x and y and turn about z (`constraints`), and each 2D collider is its outline extruded into a **slab**
`Physics2D.depth` (default 10 m) deep, centred on the object, so 2D objects collide whatever their z.
Box, circle, capsule and polygon colliders become convex hulls of the outline's points at both faces; `EdgeCollider2D` is a triangle mesh strip along its line, so it is for static scenery and kinematic platforms. `Physics2D.gravity` sets the shared
world gravity (z stays 0). `Physics2D.raycast(origin, direction, distance)` casts in the XY plane
through `physics.raycast` and resolves one tick later with a `RaycastHit2D` (the component, point,
normal, distance). Callbacks are `onCollisionEnter2D`/`Exit2D` (`Collision2D`) and
`onTriggerEnter2D`/`Exit2D`.

Additions (readiness port, compiled games, `platypus_physics_api`):

- `Physics2D.ignoreCollision(a, b, ignore)` stops two colliders touching (rapier pair filter in `platypus_physics`;
  `set_ignored` in `comp.rs`); it survives a collider rebuild and `false` lifts it (`RDY-PHY-01`).
- `ForceMode2D` (`Force`, `Impulse`) is a namespace. An `Impulse` changes `velocity` at once, since the native side reads
  rapier live (`RDY-PHY-04`). A `gravityScale` change wakes the body.
- 2D collider classes have `bounds` and `closestPoint`.
- `HingeJoint2D` (kind `hinge2d`, `joints.rs`) hinges about +z and connects `Rigidbody2D`s (`RDY-PHY-02`).
- A body without colliders gets box inertia from its object's scale (`set_mass(id, mass, size)`), so a hinged chain
  swings when pushed (`RDY-PHY-05`).

### Ragdolls

`Ragdoll` (`platypus_physics_api/src/ragdoll.rs`, tests `M11-RAG-*`, `examples/ragdoll`) makes a ragdoll from a
skeleton that animation drives until it goes limp.

- `Ragdoll.build(root, totalMass = 70, thickness = 0.2, swingLimit = 45, twistLimit = 25)` walks the bones under
  `root` (the hips), parents first. Each bone with a child gets a kinematic `Rigidbody` and a collider from the
  bone to its longest child. The collider is a capsule centred half way when the bone points within 30 degrees
  of its own local y, as exported skeletons do, and a sphere otherwise. Each body below the first gets a
  `CharacterJoint` to the nearest bone above with a body, with the given limits and its `twistAxis` set to the bone's
  length (so twist runs along the bone). Mass is spread by bone length.
  Tips get no body. It returns the number of bodies. Building again replaces the ragdoll.
- `Ragdoll.setActive(root, on)` makes the bodies dynamic (limp; they keep the speed the animation gave them) or
  kinematic again. Switch the figure's `Animator` off first, or it keeps posing the bones. `isActive(root)` reads it.
- `Ragdoll.restore(root)` puts every bone back where it was built, makes the bodies kinematic and clears their
  velocities. `Ragdoll.remove(root)` removes the bodies, colliders and joints.
- `Ragdoll.blendToAnimation(root, seconds = 0.5)` is the get-up. The bodies go kinematic where they lie and the bones
  ease from there to the animated pose; `isGettingUp(root)` reads it. Switch the `Animator` back on first. `ragdoll::late_update`
  runs after the animators and before IK.

`examples/ragdoll` is a stick figure that waves by script. Space goes limp with a shove, R restores it.

### Audio components

(declared in `platypus_engine_api`):

- `AudioSource`: `clip` (a `Sound` or a path; paths are loaded once and shared), `playOnAwake`, `volume`,
  `pitch`, `panStereo`, `loop`, `mute`, `spatialBlend`, `minDistance`, `maxDistance`, `outputBus`, and
  `play`, `stop`, `pause`, `unPause`, `playOneShot(clip, volumeScale)`. With `spatialBlend` 0 it plays flat
  on `outputBus`; above 0 (there is no partial blend) it makes an `Emitter` that follows the object and
  plays from there.
- `AudioListener`: sends `audio.setListener(position, rotation)` from its object on `onAwake` and every
  `onPreRender`, only when the pose changed. Put one on the camera's object. With none, the listener
  stays at the origin facing -z. `AudioListener.volume` is the master volume.

## Cloth

`Cloth` (Unity's) simulates a copy of its object's mesh. Code: [cloth.rs](../crates/platypus_physics/src/cloth.rs)
(the solver), [cloth_sync.rs](../crates/platypus_app/src/cloth_sync.rs) (`ClothSystem`, the `cloth.*` ops, now fed from the native registries; `cloth.ts` is deleted). Demo: [examples/cloth](../examples/cloth/src/main.tsx).

- **Solver.** `platypus_physics::cloth::Cloth` uses position-based dynamics: Verlet integration, then
  `iterations` constraint passes. Each mesh edge keeps its length (`stretching_stiffness`), vertex pairs
  across shared edges keep theirs (`bending_stiffness`), pinned vertices stay where the object holds them,
  and `ClothCollider`s (`Sphere`, `Capsule`) push vertices out. Vertices at the same spot (seams) weld into
  one particle. `ClothSettings` also has `damping`, `friction`, `acceleration` (gravity plus the external
  push) and `random_acceleration` (gusts from a small xorshift generator). Positions are in world space;
  `local_positions` gives them back in object space.
- **Ops.** `cloth.cloth id object sourceMesh targetMesh [stretch bend damping friction iterations]
  [extra acceleration] [random acceleration] useGravity [pin points] pinRadius [pin box]|null [colliders]`
  sets up (or rebuilds) a cloth; colliders are `["sphere", object, radius, center]` or `["capsule", object,
  radius, height, center]`. `cloth.remove id` drops it. `WorldViews::mesh_source` gives the source mesh's data.
- **Per tick.** After `step_physics` (and before `send_scene_moves`), `ClothSystem::step(dt, gravity, ...)`
  moves every cloth on an active object (`Physics::gravity()` supplies gravity, when `useGravity`). Pinned
  vertices follow their object; colliders follow theirs, scaled like physics colliders. The new positions go to
  `WorldViews::move_cloth_mesh`, which recomputes normals and tangents and queues one upload (only the
  latest per step). `set_cloth_mesh` first gives the cloth its own copy of the mesh under `targetMesh`.
  Cloths on removed objects are dropped (`retain`).
- **Scripts.** `Cloth` sends its settings on `onStart` (and `rebuild()`), reserves a `Mesh` for the
  simulated copy and points the object's renderer at it; `onDestroy` gives the original mesh back and frees
  the copy. It needs a `MeshRenderer` (or `SkinnedMeshRenderer`) on the same object. Settings:
  `stretchingStiffness`, `bendingStiffness`, `damping`, `useGravity`, `externalAcceleration`,
  `randomAcceleration`, `friction`, `solverIterations`, `pins` (object-space points within `pinRadius`),
  `pinBox` and `sphereColliders` / `capsuleColliders` (objects carrying those colliders).
- Cloth does not collide with rapier bodies or itself; it only feels the colliders listed on it.
- Tests: `M5-CLO-01` (solver, in `cloth.rs`), `-02` (`ClothSystem` hanging from a pinned edge, in
  `cloth_sync.rs`) and `-03` (`Cloth` ops; its JS test was deleted).

## The mixer and offline mode

`platypus_audio::Mixer` is the trait the app holds (`load`, `apply`, `poll`, `advance`).
`open_mixer(offline)` returns a kira device mixer, or an offline one when `offline` is true or no
output device could be opened (a warning is logged).

`Mixer::set_muted(bool)` (also on `Audio`) silences the main track over 0.1 s for a game paused in the
background ([platform.md](platform.md#focus-and-pausing)). `Audio` keeps the master volume scripts set
(`master`), so a master volume set while muted applies when the mute ends, and nothing else is touched.

The app opens the mixer **lazily**, on the first `audio.*` op, so games without sound never touch
a device. `--screenshot` runs mix offline (`self.screenshot.is_some()`), silently.

[offline.rs](../crates/platypus_audio/src/offline.rs) `OfflineBackend` has no device. `render(frames)`
mixes stereo frames on demand, which is how the audio tests measure output. `advance(seconds)` on
an offline mixer renders and drops that much audio, so sounds still progress and end (and
`__platypus_audio` still fires) with no device.

## Compressor and limiter

[dynamics.rs](../crates/platypus_audio/src/dynamics.rs) is one custom kira effect, added last in every full effect chain: the master
(track 0) and every bus made with `effects`. It runs after the reverb and echo, so their tails are held under the ceiling too.
It is linked stereo: it follows the louder channel, so the picture stays put. A compressor (threshold dB, ratio, attack, release,
makeup dB; a ratio of 1 is off) feeds a brickwall limiter (a ceiling in dB, instant attack so nothing passes the ceiling, a release).
With a lookahead (up to 20 ms, 5 ms is usual) the limiter takes the smallest gain any frame in the window needs, averaged over
the window, so it slopes down before a peak and never lets one past the ceiling; the track is that much late. A bus can also duck
under another (both with the full chain): while the source is over a threshold, judged by its level a block before, the bus is
turned down by an amount over the attack and back over the release.
Both are off and skipped until set. The effect reports how far it turned the last block down (dB, 0 or less, makeup left out).
Settings cross to the audio thread through atomics and take effect on the next block; the envelopes smooth the change.

Mixer ops: `compressor track [threshold ratio attack release makeup]` and `limiter track ceiling|null release` (`null` turns it off).
A track made without effects answers with an error. A track's volume, the master volume included, is applied after its effects,
so the limiter's ceiling is before the master volume.

Script API ([platypus_engine_api audio.rs](../crates/platypus_engine_api/src/audio.rs)): `Bus.setCompressor` / `removeCompressor` /
`setLimiter(ceiling, release, lookahead)` / `removeLimiter` / `gainReduction`, `duckUnder(source, amount, threshold, attack, release)` /
`stopDucking`, and for the master `audio.setMasterCompressor` / `removeMasterCompressor` /
`setMasterLimiter(ceiling, release, lookahead)` / `removeMasterLimiter` / `masterGainReduction`. `Mixer::meters()` gives each track's reduction every frame
(`Meters::reduction`); the host hands it to `platypus_engine_api::audio::set_reduction`, which `gainReduction` reads.

Tests `M11-DYN-01` (limiter) and `M11-DYN-02` (compressor).

## Music

[music.rs](../crates/platypus_audio/src/music.rs) is a player over a kira clock that ticks once a beat. A player plays one section at
a time. A section is a set of stems (pads, bass, drums, ...), looping streamed files that play together. Script API
([music.rs](../crates/platypus_engine_api/src/music.rs), `Music`): `Music.create(bpm, { beatsPerBar, bus })`,
`addStem(section, name, src, { volume, bars })`, `play(section, { at, fade })`.

- `addStem` `bars`: the stem loops over the first `bars` bars of the music's tempo and leaves out whatever the file has past them (an
  MP3's padding, a reverb tail), so it stays on the beat loop after loop. 0 (the default) loops the whole file.
- `pause()` / `resume()` / `paused`: the clock, the stems and the stingers are held together and go on together, still on the beat.
  A paused player still reports its beat. Mixer op `musicPause`; test `M11-MUS-04..05`.

- `play`: `at` is `"bar"` (the default), `"beat"` or `"now"`. All stems of the new section start on the same tick, and the old
  section fades out from that tick over `fade` seconds. The first section starts the clock, and its stems start on tick 0. An unknown
  section logs a warning and changes nothing.
- `setStemVolume(name, volume, fade)`: a level by stem name, carried into later sections with a stem of that name. `stemVolume(name)`
  reads it back.
- `stinger(src, at, volume)`: a one-shot (a hit, a fanfare) played once, not looped, on the music's track. `at` is `"beat"` (the
  default), `"bar"` or `"now"`, so it lands in time. If the clock isn't ticking, it starts, and the stinger plays on tick 0.
  Stems loop only when they are started as stems.
- `setTempo(bpm, at)`: `at` is `"bar"` (the default), `"beat"` or `"now"`. The clock's speed changes at the boundary (done as a
  delay to it, since kira's clock can't wait for its own time); beats and bars count on at the new speed, and stems started after it
  loop over bars of the new tempo, so play a section recorded at that tempo.
- `addTransition(from, to, src, bars)`: `from` may be `"*"` (any section). Switching from `from` to `to`, the file at `src` (a fill,
  a riser) plays once from the boundary for `bars` bars, and the `to` section starts when it ends.
- `stop({ fade, at })`: fades out from `at` (default now). The clock keeps counting, so the next `play` still lands on the beat.
  `remove()` stops at once and forgets the player.
- Reads: `section`, `playing`, `beat` (with the fraction, -1 before the first section), `bar`, `beatInBar`, `bpm`, `beatsPerBar`.
- Events: `onBeat(f)` / `offBeat(token)` and `onBar(f)` / `offBar(token)` are class methods returning tokens. `f` gets the beat or bar number.

Mixer ops: `musicCreate`, `musicPlay`, `musicStem`, `musicStop`, `musicRemove`. `Mixer::meters()` gives each player's beats
(`Meters::music`) and each track's reduction. The host sets the reductions directly and sends the beats through `Native::music_beats`,
so the `onBeat` / `onBar` closures run inside the scene's script scope. Each file is loaded once however many sections use it.

Known limits: kira publishes clock time only as an audio block starts. On a device the beat is carried forward from when kira last
published it (at most 50 ms), so it is no longer a block late; tempo changes use that beat too.
Stems in a section should be the same length, or they drift apart as they loop.

Tests `M11-MUS-01` (mixer: starts, bar boundary, levels) and `M11-MUS-02` (script API: stems, defaults, carried levels, beats).
`examples/music` has "explore" and "fight" sections at 120 bpm, layer toggles, and a boom past full scale under the master limiter
with its meter; its stems are synthesised by `tools/make_stems.rs`.

## Perception

`Perception` (`platypus_physics_api/src/perception.rs`) answers "can this guard see that?":

- `Perception.canSee(eye, target, fov = 90, range = 20, layerMask = all)`: the target is within `range`, inside a cone `fov`
  degrees wide around the eye's `transform.forward` (-z), and no collider on the mask lies between them. The eye's and the
  target's own objects and their children don't block (the test is `segment_objects`).
- `Perception.seen(eye, targets[], ...)`: the targets `canSee` accepts.
- `Perception.inCone(eye, point, fov, range)`: the cone and range only, walls left out.

Test `M11-PER-01`. Behaviour trees that use it: [platypus-api.md](platypus-api.md#bot-ai-navgrid-and-steering-platypus_ai-platypus_engine_apiai), `examples/guards`.

## Vehicles

`Vehicle` (`platypus_physics_api/src/vehicle.rs` over `platypus_physics/src/vehicles.rs`, test `M11-VEH-01`, `examples/vehicle`) is a
car on raycast wheels: rapier's `DynamicRayCastVehicleController` over a dynamic `Rigidbody`.

- Each wheel is a ray down from where it joins the chassis, held up by a spring. The rays exclude the chassis's own colliders.
- Forward is the engine's -z. Rapier's own forward is +x, so the controller is set to the z axis and the engine force's sign
  is flipped: a positive force drives forward.
- `Physics::step` steps the vehicles after the character controllers and before the world.
- `Vehicle.create(rigidbody)` makes one (no wheels yet; a null vehicle if the body isn't made).
- `addWheel(at, radius, suspension = 0.3, stiffness = 20, grip = 10)` returns the wheel's index. `at` is in the body's local
  space, `suspension` the spring's length at rest in metres, `grip` how much force the tyre takes before it slides.
- `setEngine(i, force)`, `setBrake(i, force)` and `setSteering(i, degrees)` (positive turns left) are set each frame, per wheel.
- `wheelGrounded(i)`, `wheelPosition(i)` (world) and `wheelSpin(i)` (degrees) place the wheels' meshes. `wheelCount` and `speed`
  (metres a second) are properties. `destroy()` takes the wheels off; the body stays.
- `addAntiRollBar(left, right, stiffness)` ties two wheels of one axle (stiffness in newtons per metre, a few thousand for a car;
  false for a wheel it hasn't): the side whose spring is more extended is pushed down and the other up, so the body rolls less.
- `wheelSideSlip(i)` is the sideways speed at the tyre's contact in metres a second (0 off the ground): past a few, play a skid
  sound or leave marks.
- Driving or steering wakes a sleeping chassis (rapier's wheels push it without waking it, so a parked car once never drove off).

Tuning, from the example: a heavy chassis (900 kg), moderate grip so the tyres slide before a high car rolls over, and less
steering lock at speed. `Vehicle.create` needs the body made, which the next physics step does, so the example retries after
`await Time.nextFrame()` until it gets wheels. The wheel meshes are primitives, so they destroy the capsule colliders
`createPrimitive` gives them.

## Known limits

- Colliders follow scale changes: setting `localScale` or reparenting calls `scaleListeners`
  (`scene.ts`), and every collider on the object and its children whose world scale changed since
  it was made rebuilds its shape. Joint anchors don't follow.
- Physics is reset on hot reload (a new `Physics` and empty `Attachments`), so body IDs are not preserved and velocities are lost; `Rigidbody` components are rebuilt from the restored scenes (M4-PHY-04 is not done; see [scripting.md](scripting.md#hot-reload)).
- rapier's character autostep fails if a move pushes down as steeply as it moves forward. A
  strong downward pull can stop a character climbing a step.
- Collision handlers' ops apply one tick late (see above), and ray hits arrive one tick after the ask.
- Character moves wait a step after colliders are added or removed (`dirty`): rapier's query structures
  only learn them in a step, and moving through a floor made this tick would be wrong. Setting a body's
  properties no longer marks the world dirty.
- `physics.mesh` colliders are for static geometry; use `convex` for moving ones.
- `Time.timeScale` scales the fixed-tick clock (fewer ticks in slow motion, none at 0), not the step size (`M11-JOB-06`).
- **Worker pool.** `platypus_physics` enables rapier's `parallel` feature, so the broad phase, narrow phase and island solving
  run on the engine's worker pool (`platypus_jobs`, see [README.md](README.md#the-frame-pipeline)). Poses and contact order are the
  same every run (`M11-JOB-05`); about 1.5x on 4 threads for 384 boxes. `examples/threads` measures it (`PLATYPUS_JOBS` sets the pool size).
- **Async simulation** (`Physics.asyncSimulation`, off by default; `PLATYPUS_ASYNC_PHYSICS=1` starts it on, for comparisons;
  `platypus_physics_api/src/asynchronous.rs`). The fixed tick's step runs on a pool worker: the world is moved out of the state
  and an empty one stands in. It comes back before the next fixed tick, or at the first physics call (`st()` finishes it), so
  queries and writes never disagree with the world they see. Objects and the drawn frame show the last finished step, one tick behind.
  Contact hooks run before the next `onFixedUpdate`. A script's move of a body's object while the step runs wins over the step's pose.
  Poses are the same as stepping in turn. `examples/threads`: 10.6-11.1 ms a frame to 9.3-9.5 ms.
- `PolygonCollider2D` is convex: a concave outline becomes the hull of its points.
