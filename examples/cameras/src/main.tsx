// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Virtual cameras: a cart laps a track and three shots watch it. The real camera has a
// `CameraBrain`, which always shows the live `VirtualCamera` with the highest priority and blends
// (1.2 s) when that changes. 1 is a wide shot from a tower, 2 rides behind the cart (its offset
// turns with it, damped), 3 is a handheld close-up from the infield (noise, a narrow lens, kept
// inside the infield box), 4 runs on a dolly track (`setTrack`: a curved rail outside the ring,
// `autoDolly` keeping level with the cart). Space shakes the camera; the shake fades by itself.
//
// C plays a cutscene (`Timeline`): a drone flies over the track on position keys while the
// timeline switches two cutscene shots on in turn (their high priority takes over the brain, which
// blends between them), shows captions from its events, and hands back when it ends.

const SHOTS = ["wide", "chase", "handheld", "dolly"];
const hud = { shot: 0, caption: "" };
let refresh = () => {};

class Track extends Component {
  private cart: GameObject | null = null;
  private shots: VirtualCamera[] = [];
  private brain: CameraBrain | null = null;
  private angle = 0;
  private cutscene: Timeline | null = null;

  /** The drone's flight and its two shots, switched by the timeline. */
  private buildCutscene() {
    const drone = GameObject.createPrimitive("sphere", { position: new Vector3(-14, 6, -14), scale: Vector3.one.scale(0.6) });
    drone.getComponent(MeshRenderer)!.material = new Material(Color.hex("#e07a5f"), Color.hex("#e07a5f"), 0.8);
    const low = new GameObject("Cutscene: low");
    low.addComponent(VirtualCamera, { follow: drone, lookAt: drone, offset: new Vector3(3, -2, 5), damping: 0.2, fieldOfView: 55, priority: 50 });
    const high = new GameObject("Cutscene: high", { position: new Vector3(0, 22, 0.1) });
    high.addComponent(VirtualCamera, { lookAt: drone, fieldOfView: 70, priority: 50 });
    low.enabled = false;
    high.enabled = false;
    const caption = (text: string) => () => {
      hud.caption = text;
    };
    this.cutscene = Timeline.create()
      .positionKey(drone, 0, new Vector3(-14, 6, -14))
      .positionKey(drone, 3, new Vector3(0, 3, 0), "outCubic")
      .positionKey(drone, 6, new Vector3(14, 8, 12), "inCubic")
      .active(low, 0, 3)
      .active(high, 3, 6)
      .event(0, caption("A drone comes in low..."))
      .event(3, caption("...over the infield..."))
      .event(5, caption("...and away."))
      .onFinished(caption(""));
  }

  override onStart() {
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-55, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const grass = GameObject.createPrimitive("plane", { scale: Vector3.one.scale(4) });
    grass.getComponent(MeshRenderer)!.material = new Material(Color.hex("#4f7a46"), Color.black, 0.1);
    // The track: a ring of dark tiles, and posts round the outside.
    for (let i = 0; i < 48; i++) {
      const a = (i / 48) * Math.PI * 2;
      const tile = GameObject.createPrimitive("cube", { position: new Vector3(Math.cos(a) * 9, 0.02, Math.sin(a) * 9), scale: new Vector3(1.4, 0.04, 2.6) });
      tile.transform.rotation = Quaternion.euler(0, -a * 57.2958, 0);
      tile.getComponent(MeshRenderer)!.material = new Material(Color.hex("#3a3d44"), Color.black, 0.3);
      if (i % 4 === 0) {
        const post = GameObject.createPrimitive("cylinder", { position: new Vector3(Math.cos(a) * 11, 0.6, Math.sin(a) * 11), scale: new Vector3(0.2, 0.6, 0.2) });
        post.getComponent(MeshRenderer)!.material = new Material(i % 8 === 0 ? Color.hex("#e07a5f") : Color.hex("#f4f1de"), Color.black, 0.4);
      }
    }
    const cart = GameObject.createPrimitive("cube", { position: new Vector3(9, 0.4, 0), scale: new Vector3(0.9, 0.5, 1.6) });
    cart.getComponent(MeshRenderer)!.material = new Material(Color.hex("#f2cc8f"), Color.black, 0.6);
    this.cart = cart;

    // The shots.
    const tower = new GameObject("Wide shot", { position: new Vector3(0, 16, 18) });
    const wide = tower.addComponent(VirtualCamera, { lookAt: cart, fieldOfView: 50, priority: 10 });
    const chaseGo = new GameObject("Chase shot");
    const chase = chaseGo.addComponent(VirtualCamera, { follow: cart, lookAt: cart, offset: new Vector3(0, 2.2, 5), offsetInTargetSpace: true, damping: 0.35, fieldOfView: 65, priority: 0 });
    const handGo = new GameObject("Handheld shot");
    const hand = handGo.addComponent(VirtualCamera, {
      follow: cart, lookAt: cart, offset: new Vector3(-4, 1.4, 0), damping: 0.6, fieldOfView: 35, priority: 0,
      noiseAmplitude: 0.12, noiseFrequency: 0.6, confine: true, confineMin: new Vector3(-6, 0.5, -6), confineMax: new Vector3(6, 4, 6),
    });
    // A dolly on a curved rail outside the far side of the ring, keeping level with the cart
    // (`autoDolly`) and parking at the rail's end while the cart is round the other side.
    const rail: Vector3[] = [];
    for (let i = 0; i <= 6; i++) {
      const a = Math.PI * (1.15 + (i / 6) * 0.7);
      rail.push(new Vector3(Math.cos(a) * 14, 1.2, Math.sin(a) * 14));
    }
    for (const p of rail) {
      const sleeper = GameObject.createPrimitive("cube", { position: new Vector3(p.x, 0.05, p.z), scale: new Vector3(0.8, 0.1, 0.8) });
      sleeper.getComponent(MeshRenderer)!.material = new Material(Color.hex("#6b4f3a"), Color.black, 0.2);
    }
    const dollyGo = new GameObject("Dolly shot");
    const dolly = dollyGo.addComponent(VirtualCamera, { follow: cart, lookAt: cart, autoDolly: true, damping: 0.4, fieldOfView: 45, priority: 0 });
    dolly.setTrack(Spline.create(rail, false, 0.5, "auto"));
    this.shots = [wide, chase, hand, dolly];

    const cam = new GameObject("Main Camera", { position: new Vector3(0, 16, 18) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#a9c6dc") });
    this.brain = cam.addComponent(CameraBrain, { blendTime: 1.2 });
    this.buildCutscene();
  }

  private pick(i: number) {
    hud.shot = i;
    this.shots.forEach((s, j) => {
      s.priority = j === i ? 20 : j === 0 ? 10 : 0;
    });
  }

  override onUpdate(dt: number) {
    for (let i = 0; i < SHOTS.length; i++) if (input.getKeyDown(`Digit${i + 1}`)) this.pick(i);
    if (input.getKeyDown("Space")) this.brain?.shake(0.4, 0.5);
    if (input.getKeyDown("KeyC")) this.cutscene?.play();
    // Round the ring, facing the way it goes (forward is -z).
    this.angle += dt * 0.35;
    const cart = this.cart;
    if (cart) {
      const a = this.angle;
      const at = new Vector3(Math.cos(a) * 9, 0.4, Math.sin(a) * 9);
      cart.transform.position = at;
      cart.transform.lookAt(at.add(new Vector3(-Math.sin(a), 0, Math.cos(a))));
    }
    refresh();
  }
}

register({ Track });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Virtual cameras</text>
      {SHOTS.map((s, i) => (
        <text key={s} style={{ color: i === hud.shot ? "#f0c674" : "#c8d4e4", fontSize: 13 }}>{`${i + 1}  ${s}`}</text>
      ))}
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>Space shake  ·  C cutscene</text>
      {hud.caption !== "" && <text style={{ color: "#f0c674", fontSize: 14 }}>{hud.caption}</text>}
    </box>
  );
}

createRoot().render(<Hud />);
