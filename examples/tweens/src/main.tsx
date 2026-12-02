// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Tweens: twelve cubes slide back and forth, each with its own easing curve (`Tween.move(..)
// .loops(-1, "yoyo")`), a cube in front pops and spins when Space is pressed (`Tween.scale` with
// `outBack`, `Tween.rotate` with `outElastic`, a white flash fading out with `Tween.color`), the counter counts up with `Tween.value`, and a
// cube on the left leaps and rolls over and over, its tweens one after another (`TweenSequence`).
// P pauses time (`Time.timeScale = 0`): the eased cubes stop, the counter's unscaled tween goes on.

const EASES: Ease[] = [
  "linear", "inQuad", "outQuad", "inOutQuad", "inCubic", "outCubic",
  "inOutSine", "inOutExpo", "inBack", "outBack", "outElastic", "outBounce",
];

/** A bright colour around the colour wheel (`hue` 0 to 1). */
function hueColor(hue: number): Color {
  const channel = (offset: number) => 0.55 + 0.4 * Math.cos(2 * Math.PI * (hue + offset));
  return new Color(channel(0), channel(2 / 3), channel(1 / 3), 1);
}

const POP_COLOR = Color.hex("#f2a541");
const hud = { count: 0, paused: false };
let refresh = () => {};

class Showcase extends Component {
  private popper: GameObject | null = null;
  private hopper: GameObject | null = null;
  private popMaterial: Material | null = null;
  private flash: Tween | null = null;
  private turns = 0;

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 4, 13) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1d2330") });
    cam.transform.lookAt(new Vector3(0, 2.6, 0));
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });

    EASES.forEach((ease, i) => {
      const y = 5.6 - i * 0.48;
      const cube = GameObject.createPrimitive("cube", { position: new Vector3(-4, y, 0), scale: Vector3.one.scale(0.36) });
      const hue = i / EASES.length;
      cube.getComponent(MeshRenderer)!.material = new Material(hueColor(hue), Color.black, 0.4);
      // Out to the right and back for ever, each with its own curve.
      Tween.move(cube, new Vector3(4, y, 0), 1.6, ease).loops(-1, "yoyo").delay(0.3);
    });

    const popper = GameObject.createPrimitive("cube", { position: new Vector3(0, 0.8, 3), scale: Vector3.one.scale(0.2) });
    this.popMaterial = new Material(POP_COLOR, Color.black, 0.6);
    popper.getComponent(MeshRenderer)!.material = this.popMaterial;
    this.popper = popper;
    this.pop();

    const hopper = GameObject.createPrimitive("cube", { position: new Vector3(-3, 0.3, 3), scale: Vector3.one.scale(0.5) });
    hopper.getComponent(MeshRenderer)!.material = new Material(Color.hex("#4fb0c6"), Color.black, 0.6);
    this.hopper = hopper;
    this.hop();
  }

  /** The left cube leaps over to the right, rolling as it goes, rests, and starts again: one
   * tween after another (`TweenSequence`). */
  private hop() {
    const h = this.hopper;
    if (!h) return;
    h.transform.position = new Vector3(-3, 0.3, 3);
    h.transform.rotation = Quaternion.identity;
    new TweenSequence()
      .append(Tween.move(h, new Vector3(-3, 1.5, 3), 0.35, "outQuad"))
      .append(Tween.move(h, new Vector3(-1, 1.5, 3), 0.6, "inOutSine"))
      .join(Tween.rotate(h, Quaternion.euler(0, 0, -180), 0.6, "inOutQuad"))
      .append(Tween.move(h, new Vector3(-1, 0.3, 3), 0.35, "outBounce"))
      .interval(0.5)
      .onComplete(() => this.hop());
  }

  /** The front cube pops up to full size and spins a quarter turn. */
  private pop() {
    const p = this.popper;
    if (!p) return;
    Tween.killAll(p);
    p.transform.localScale = Vector3.one.scale(0.2);
    this.turns++;
    Tween.scale(p, Vector3.one.scale(1.1), 0.6, "outBack");
    Tween.rotate(p, Quaternion.euler(0, this.turns * 90, 0), 1.2, "outElastic");
    // A white flash fading back to its own colour.
    const mat = this.popMaterial;
    if (mat) {
      this.flash?.kill();
      this.flash = Tween.color(Color.white, POP_COLOR, 0.8, (c) => {
        mat.color = c;
      }, "outQuad");
    }
    // The counter climbs to the next hundred, on real time.
    const from = hud.count;
    Tween.value(from, from + 100, 1.5, (v) => {
      hud.count = Math.round(v);
      refresh();
    }, "outCubic").unscaled();
  }

  override onUpdate() {
    if (input.getKeyDown("Space")) this.pop();
    if (input.getKeyDown("KeyP")) {
      hud.paused = !hud.paused;
      Time.timeScale = hud.paused ? 0 : 1;
    }
    refresh();
  }
}

register({ Showcase });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ width: "100%", height: "100%", pointerEvents: "none" }}>
      <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4 }}>
        <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Tweens</text>
        <text style={{ color: "#f0c674", fontSize: 22, fontWeight: 700 }}>{`${hud.count}`}</text>
        <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${Tween.count()} tweens${hud.paused ? "  ·  time paused" : ""}`}</text>
        <text style={{ color: "#8f9bb0", fontSize: 12 }}>Space pop  ·  P pause time</text>
      </box>
      <box style={{ position: "absolute", right: 16, top: 16, flexDirection: "column", gap: 2 }}>
        {EASES.map((e) => (
          <text key={e} style={{ color: "#8f9bb0", fontSize: 12 }}>{e}</text>
        ))}
      </box>
    </box>
  );
}

createRoot().render(<Hud />);
