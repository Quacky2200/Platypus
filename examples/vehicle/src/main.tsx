// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// A car on raycast wheels (`Vehicle`): a box chassis on four sprung wheels, driven by its back
// wheels and steered by its front ones. W drives, S brakes and then backs up, A / D steer. There is
// a ramp to jump and a field of cones to knock over; a chase camera (`VirtualCamera` and
// `CameraBrain`) follows. The wheels' meshes go where the vehicle says (`wheelPosition`) and spin
// with them (`wheelSpin`). Anti-roll bars and a low `centerOfMass` keep it level; the HUD shows when
// the tyres skid (`wheelSideSlip`).

const hud = { speed: 0, grounded: 4, slip: 0 };
let refresh = () => {};

const WHEELS = [
  { at: new Vector3(-0.85, -0.25, -1.3), front: true },
  { at: new Vector3(0.85, -0.25, -1.3), front: true },
  { at: new Vector3(-0.85, -0.25, 1.3), front: false },
  { at: new Vector3(0.85, -0.25, 1.3), front: false },
];

class Drive extends Component {
  private car: Vehicle | null = null;
  private body: GameObject | null = null;
  private wheels: GameObject[] = [];
  private steer = 0;

  override onStart() {
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-55, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const ground = GameObject.createPrimitive("cube", { position: new Vector3(0, -0.5, 0), scale: new Vector3(120, 1, 120) });
    ground.getComponent(MeshRenderer)!.material = new Material(Color.hex("#5b6b4e"), Color.black, 0.1);
    // A ramp ahead, and cones to knock over.
    const ramp = GameObject.createPrimitive("cube", { position: new Vector3(0, 0.6, -22), rotation: Quaternion.euler(14, 0, 0), scale: new Vector3(5, 0.4, 8) });
    ramp.getComponent(MeshRenderer)!.material = new Material(Color.hex("#a39171"), Color.black, 0.3);
    for (let i = 0; i < 18; i++) {
      const cone = GameObject.createPrimitive("cylinder", { position: new Vector3(-10 + (i % 6) * 1.6, 0.4, -6 - Math.floor(i / 6) * 1.6), scale: new Vector3(0.35, 0.4, 0.35) });
      cone.getComponent(MeshRenderer)!.material = new Material(Color.hex("#e76f51"), Color.black, 0.5);
      cone.addComponent(Rigidbody, { mass: 2 });
    }

    // The chassis: a dynamic box; the vehicle hangs wheels under it.
    const body = GameObject.createPrimitive("cube", { position: new Vector3(0, 1.4, 0), scale: new Vector3(1.6, 0.5, 3.2) });
    body.getComponent(MeshRenderer)!.material = new Material(Color.hex("#2a9d8f"), Color.black, 0.7);
    const rb = body.addComponent(Rigidbody, { mass: 900 });
    this.body = body;
    for (const w of WHEELS) {
      const mesh = GameObject.createPrimitive("cylinder", { scale: new Vector3(0.7, 0.12, 0.7) });
      mesh.getComponent(MeshRenderer)!.material = new Material(Color.hex("#222222"), Color.black, 0.3);
      // The wheels are only drawn (the vehicle's rays are its wheels): no collider of their own.
      mesh.getComponent(CapsuleCollider)?.destroy();
      this.wheels.push(mesh);
    }
    this.makeCar(rb);

    const chaseGo = new GameObject("Chase shot");
    chaseGo.addComponent(VirtualCamera, { follow: body, lookAt: body, offset: new Vector3(0, 3, 8), offsetInTargetSpace: true, damping: 0.25, fieldOfView: 60 });
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 4, 9) });
    cam.addComponent(Camera, { backgroundColor: Color.hex("#a9c6dc") });
    cam.addComponent(CameraBrain, { blendTime: 0 });
  }

  /** The vehicle needs its body made first (the next physics step makes it). */
  private async makeCar(rb: Rigidbody) {
    while (!this.car) {
      await Time.nextFrame();
      const car = Vehicle.create(rb);
      if (car.wheelCount === 0 && WHEELS.length > 0) {
        // Moderate grip: the tyres slide before the car rolls over.
        for (const w of WHEELS) car.addWheel(w.at, 0.35, 0.35, 28, 4);
        // An anti-roll bar on each axle and a centre of mass down at the axles keep it flatter.
        car.addAntiRollBar(0, 1, 9000);
        car.addAntiRollBar(2, 3, 9000);
        rb.centerOfMass = new Vector3(0, -0.3, 0);
      }
      if (car.wheelCount > 0) this.car = car;
    }
  }

  override onUpdate(dt: number) {
    const car = this.car;
    const body = this.body;
    if (!car || !body) return;
    const forwardSpeed = body.getComponent(Rigidbody)!.velocity.dot(body.transform.forward);
    let engine = 0;
    let brake = 0;
    if (input.getKey("KeyW")) engine = 1600;
    if (input.getKey("KeyS")) {
      if (forwardSpeed > 0.5) brake = 60;
      else engine = -1400;
    }
    const want = (input.getKey("KeyA") ? 1 : 0) - (input.getKey("KeyD") ? 1 : 0);
    // Less lock at speed, as real steering has.
    const lock = 28 * Math.max(0.3, 1 - Math.abs(forwardSpeed) / 25);
    this.steer = Mathf.moveTowards(this.steer, want * lock, dt * 90);
    WHEELS.forEach((w, i) => {
      car.setEngine(i, w.front ? 0 : engine);
      car.setBrake(i, brake);
      car.setSteering(i, w.front ? this.steer : 0);
      // The wheel mesh: at the wheel, turned with the car and its steering, spun about its axle.
      const mesh = this.wheels[i];
      mesh.transform.position = car.wheelPosition(i);
      const steer = w.front ? this.steer : 0;
      mesh.transform.rotation = body.transform.rotation.mul(Quaternion.euler(0, steer, 0)).mul(Quaternion.euler(car.wheelSpin(i), 0, 90));
    });
    hud.speed = car.speed;
    hud.grounded = [0, 1, 2, 3].filter((i) => car.wheelGrounded(i)).length;
    hud.slip = Math.max(car.wheelSideSlip(0), car.wheelSideSlip(1), car.wheelSideSlip(2), car.wheelSideSlip(3));
    refresh();
  }
}

register({ Drive });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Vehicle</text>
      <text style={{ color: "#f0c674", fontSize: 20 }}>{`${Math.round(hud.speed * 3.6)} km/h`}</text>
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${hud.grounded} of 4 wheels on the ground`}</text>
      <text style={{ color: hud.slip > 2 ? "#e76f51" : "#c8d4e4", fontSize: 13 }}>{hud.slip > 2 ? "Skidding!" : `Side slip ${hud.slip.toFixed(1)} m/s`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>W drive  ·  S brake / back up  ·  A D steer</text>
    </box>
  );
}

createRoot().render(<Hud />);
