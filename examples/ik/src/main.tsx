// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Inverse kinematics: a ball drifts about, and three rigs follow it after their own fashion.
// A two-bone arm (`TwoBoneIK`) reaches for it, its elbow kept up by a hint; an eight-joint
// tentacle (`ChainIK`, FABRIK) reaches with every joint; a head on a post (`AimIK`) watches it,
// turning at most 70 degrees. Keys: 1 / 2 / 3 switch each rig's IK on and off (its weight eases
// between 0 and 1), Space pauses the ball.

const hud = { arm: true, tentacle: true, head: true, paused: false };
let refresh = () => {};

/** A joint: an empty object at the joint, with a limb mesh above it reaching `length` up. */
function joint(name: string, parent: GameObject | null, at: Vector3, length: number, color: Color, thickness: number): GameObject {
  const j = new GameObject(name, { position: at });
  if (parent) j.transform.setParent(parent.transform, true);
  const limb = GameObject.createPrimitive("cylinder", {
    position: at.add(new Vector3(0, length / 2, 0)),
    scale: new Vector3(thickness, length / 2, thickness),
  });
  limb.getComponent(MeshRenderer)!.material = new Material(color, Color.black, 0.5);
  limb.transform.setParent(j.transform, true);
  const knob = GameObject.createPrimitive("sphere", { position: at, scale: Vector3.one.scale(thickness * 1.3) });
  knob.getComponent(MeshRenderer)!.material = new Material(Color.hex("#d9d4cc"), Color.black, 0.4);
  knob.transform.setParent(j.transform, true);
  return j;
}

class Rigs extends Component {
  private ball: GameObject | null = null;
  private time = 0;
  private arm: TwoBoneIK | null = null;
  private tentacle: ChainIK | null = null;
  private head: AimIK | null = null;

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 4.5, 11) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1c2230") });
    cam.transform.lookAt(new Vector3(0, 1.8, 0));
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const floor = GameObject.createPrimitive("plane", { scale: Vector3.one.scale(2) });
    floor.getComponent(MeshRenderer)!.material = new Material(Color.hex("#3b4455"), Color.black, 0.2);

    const ball = GameObject.createPrimitive("sphere", { position: new Vector3(0, 2, 1), scale: Vector3.one.scale(0.4) });
    ball.getComponent(MeshRenderer)!.material = new Material(Color.hex("#f2a541"), new Color(0.55, 0.3, 0.08, 1), 0.7);
    this.ball = ball;

    // The arm: shoulder, elbow, wrist; a hint above keeps the elbow up.
    const orange = Color.hex("#e07a5f");
    const shoulder = joint("Shoulder", null, new Vector3(-2.5, 0, 0), 2.0, orange, 0.18);
    const elbow = joint("Elbow", shoulder, new Vector3(-2.5, 2.0, 0), 1.8, orange, 0.15);
    const wrist = joint("Wrist", elbow, new Vector3(-2.5, 3.8, 0), 0.3, orange, 0.12);
    const hint = new GameObject("Elbow hint", { position: new Vector3(-2.5, 5, -2) });
    this.arm = shoulder.addComponent(TwoBoneIK, { root: shoulder, mid: elbow, tip: wrist, target: ball, hint });

    // The tentacle: eight joints of 0.45 m.
    const green = Color.hex("#81b29a");
    let parent: GameObject | null = null;
    let first: GameObject | null = null;
    for (let i = 0; i < 8; i++) {
      const j = joint(`Tentacle ${i}`, parent, new Vector3(2.5, i * 0.45, 0), 0.45, green, 0.16 - i * 0.012);
      if (!first) first = j;
      parent = j;
    }
    this.tentacle = first!.addComponent(ChainIK, { root: first, tip: parent, target: ball, iterations: 12 });

    // The head on a post: its face (a nose) points along its forward.
    const post = GameObject.createPrimitive("cylinder", { position: new Vector3(0, 0.75, -3), scale: new Vector3(0.12, 0.75, 0.12) });
    post.getComponent(MeshRenderer)!.material = new Material(Color.hex("#8d99ae"), Color.black, 0.4);
    const head = GameObject.createPrimitive("sphere", { position: new Vector3(0, 1.9, -3), scale: Vector3.one.scale(0.8) });
    head.getComponent(MeshRenderer)!.material = new Material(Color.hex("#f4f1de"), Color.black, 0.5);
    const nose = GameObject.createPrimitive("cube", { position: new Vector3(0, 1.9, -2.55), scale: new Vector3(0.15, 0.15, 0.3) });
    nose.getComponent(MeshRenderer)!.material = new Material(Color.hex("#3d405b"), Color.black, 0.5);
    nose.transform.setParent(head.transform, true);
    // The nose is on the head's +z (towards the camera), so that is the axis that aims.
    this.head = head.addComponent(AimIK, { target: ball, maxAngle: 70, aimAxis: new Vector3(0, 0, 1) });
  }

  override onUpdate(dt: number) {
    if (input.getKeyDown("Digit1")) hud.arm = !hud.arm;
    if (input.getKeyDown("Digit2")) hud.tentacle = !hud.tentacle;
    if (input.getKeyDown("Digit3")) hud.head = !hud.head;
    if (input.getKeyDown("Space")) hud.paused = !hud.paused;
    if (!hud.paused) this.time += dt;
    const t = this.time;
    if (this.ball) {
      // A slow figure of eight in front of the rigs.
      this.ball.transform.position = new Vector3(Math.sin(t * 0.6) * 3, 2.2 + Math.sin(t * 1.3) * 1, 1 + Math.sin(t * 1.2) * 1.2);
    }
    // Weights ease towards on or off, so switching blends rather than snaps.
    const ease = (w: number, on: boolean) => Mathf.moveTowards(w, on ? 1 : 0, dt * 2);
    if (this.arm) this.arm.weight = ease(this.arm.weight, hud.arm);
    if (this.tentacle) this.tentacle.weight = ease(this.tentacle.weight, hud.tentacle);
    if (this.head) this.head.weight = ease(this.head.weight, hud.head);
    refresh();
  }
}

register({ Rigs });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  const onOff = (v: boolean) => (v ? "on" : "off");
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Inverse kinematics</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`1  arm (TwoBoneIK): ${onOff(hud.arm)}`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`2  tentacle (ChainIK): ${onOff(hud.tentacle)}`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`3  head (AimIK): ${onOff(hud.head)}`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>{`Space ${hud.paused ? "moves" : "pauses"} the ball`}</text>
    </box>
  );
}

createRoot().render(<Hud />);
