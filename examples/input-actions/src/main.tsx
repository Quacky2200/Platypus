// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Input actions: a ball you roll and jump with actions instead of keys, and a menu (Tab) where
// every binding can be changed: click a binding, then press the key or pad button you want
// (Escape cancels). The choices are kept in PlayerPrefs, and the prompts at the bottom name the
// buttons of whatever you used last (keyboard, Xbox or PlayStation pad). Two actions use
// interactions: a double tap of Shift dashes, and Ctrl+R (a chord: R with Control as its
// modifier) held for 0.6 s puts the ball back in the middle.

// The actions file, as the editor will one day write it (JSON: bindings of different shapes).
const ACTIONS = `{
  "format": "platypus.inputactions", "version": 1,
  "maps": [
    { "name": "Player", "actions": [
      { "name": "Move", "type": "vector2", "bindings": [
        { "up": "key:KeyW", "down": "key:KeyS", "left": "key:KeyA", "right": "key:KeyD" },
        { "up": "key:ArrowUp", "down": "key:ArrowDown", "left": "key:ArrowLeft", "right": "key:ArrowRight" },
        { "path": "pad:LeftStick" } ] },
      { "name": "Jump", "type": "button", "bindings": [ { "path": "key:Space" }, { "path": "pad:South" } ] },
      { "name": "Boost", "type": "button", "bindings": [ { "path": "key:ShiftLeft" }, { "path": "pad:RightTrigger" } ] },
      { "name": "Menu", "type": "button", "bindings": [ { "path": "key:Tab" }, { "path": "pad:Start" } ] },
      { "name": "Dash", "type": "button", "interaction": "doubleTap",
        "bindings": [ { "path": "key:ShiftLeft" }, { "path": "pad:West" } ] },
      { "name": "Respawn", "type": "button", "interaction": { "type": "hold", "duration": 0.6 },
        "bindings": [ { "path": "key:KeyR", "modifiers": ["key:ControlLeft|key:ControlRight"] }, { "path": "pad:Select" } ] } ] },
    { "name": "UI", "enabled": false, "actions": [
      { "name": "Close", "type": "button", "bindings": [ { "path": "key:Escape" }, { "path": "pad:East" } ] } ] }
  ]
}`;

const PREFS_KEY = "inputActions.overrides";

const ui = { menu: false, waiting: "", message: "", grounded: true };
let refresh = () => {};

class Roller extends Component {
  private body: Rigidbody | null = null;
  private move = InputActions.find("Player/Move");
  private jump = InputActions.find("Player/Jump");
  private boost = InputActions.find("Player/Boost");

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 9, 12) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#202833") });
    cam.transform.lookAt(Vector3.zero);
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const floor = new GameObject("Floor");
    const mesh = new GameObject("Floor mesh", { parent: floor, scale: Vector3.one.scale(2) });
    mesh.addComponent(MeshRenderer, { mesh: "plane", material: new Material(Color.hex("#56657a"), Color.black, 0.2) });
    floor.addComponent(BoxCollider, { size: new Vector3(20, 0.2, 20), center: new Vector3(0, -0.1, 0) });

    const ball = GameObject.createPrimitive("sphere", { position: new Vector3(0, 1, 0) });
    this.body = ball.addComponent(Rigidbody, { mass: 1 });
    ball.getComponent(MeshRenderer)!.material = new Material(Color.hex("#f2a541"), Color.black, 0.6);

    // The jump is an event: it fires once per press whatever the frame rate.
    this.jump.onPerformed(() => {
      if (!ui.menu && this.body && Math.abs(this.body.velocity.y) < 0.05) {
        this.body.addForce(new Vector3(0, 6, 0), ForceMode.Impulse);
      }
    });
    // Interactions: a double tap of Boost dashes; Ctrl+R (a chord) held 0.6 s puts the ball back.
    InputActions.find("Player/Dash").onPerformed(() => {
      if (ui.menu || !this.body) return;
      const v = this.move.readVector2();
      const dir = v.magnitude > 0.1 ? new Vector3(v.x, 0, -v.y).normalized : new Vector3(0, 0, -1);
      this.body.addForce(dir.scale(7), ForceMode.Impulse);
      ui.message = "dash";
      refresh();
    });
    const respawn = InputActions.find("Player/Respawn");
    respawn.onStarted(() => {
      ui.message = "keep holding to respawn";
      refresh();
    });
    respawn.onCanceled(() => {
      if (!respawn.isPressed) ui.message = "";
      refresh();
    });
    respawn.onPerformed(() => {
      if (!this.body) return;
      this.body.gameObject.transform.position = new Vector3(0, 1, 0);
      this.body.velocity = Vector3.zero;
      ui.message = "respawned";
      refresh();
    });
    InputActions.find("Player/Menu").onPerformed(() => openMenu(true));
    InputActions.find("UI/Close").onPerformed(() => {
      if (!InputActions.isRebinding) openMenu(false);
    });
  }

  override onFixedUpdate() {
    if (!this.body || ui.menu) return;
    const v = this.move.readVector2();
    const push = this.boost.isPressed ? 22 : 11;
    // Up on the stick or W rolls away from the camera (-z).
    this.body.addForce(new Vector3(v.x * push, 0, -v.y * push), ForceMode.Force);
  }
}

/** The menu takes the UI map and leaves the player's. */
function openMenu(open: boolean) {
  ui.menu = open;
  if (open) {
    InputActions.disableMap("Player");
    InputActions.enableMap("UI");
  } else {
    InputActions.disableMap("UI");
    InputActions.enableMap("Player");
  }
  refresh();
}

InputActions.load(ACTIONS);
InputActions.loadOverrides(PlayerPrefs.getString(PREFS_KEY, "{}"));
register({ Roller });

/** Starts listening for the next press for one binding's part. */
function rebind(action: InputAction, binding: number, part: string) {
  ui.waiting = `${action.name} ${binding}/${part}`;
  ui.message = "Press a key or button, Ctrl / Shift / Alt held for a chord (Escape cancels)";
  refresh();
  action.startRebind(binding, part, (path: string) => {
    ui.waiting = "";
    if (path === "") {
      ui.message = "Cancelled";
    } else {
      const clash = InputActions.conflicts(action.map, path, action);
      const name = action.bindingDisplayName(binding, part);
      ui.message = clash.length > 0 ? `${name} is also bound to ${clash.join(", ")}` : `Bound to ${name}`;
      PlayerPrefs.setString(PREFS_KEY, InputActions.saveOverrides());
    }
    refresh();
  }, true);
}

function resetAll() {
  InputActions.loadOverrides("{}");
  PlayerPrefs.setString(PREFS_KEY, "{}");
  ui.message = "Bindings reset";
  refresh();
}

addStyleSheet(`
  .row { flex-direction: row; gap: 8px; align-items: center; }
  .key { padding: 3px 9px; border-radius: 5px; background-color: #39465a; color: #eef3fa; font-size: 13px; cursor: pointer; }
  .key:hover { background-color: #4f6280; }
  .key.waiting { background-color: #c98a2b; }
  .label { color: #c8d4e4; font-size: 13px; width: 70px; }
`);

function BindingButtons(props: { action: InputAction }) {
  const a = props.action;
  const cells: UiElement[] = [];
  for (let b = 0; b < a.bindingCount; b++) {
    for (const part of a.bindingParts(b)) {
      const id = `${a.name} ${b}/${part}`;
      const label = (part === "" ? "" : `${part} `) + a.bindingDisplayName(b, part);
      cells.push(
        <box key={id} className={ui.waiting === id ? "key waiting" : "key"} onClick={() => rebind(a, b, part)}>
          <text>{label}</text>
        </box>,
      );
    }
  }
  return (
    <box className="row" style={{ flexWrap: "wrap" }}>
      <text className="label">{a.name}</text>
      {cells}
    </box>
  );
}

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((t) => t + 1);
  }, []);
  const name = (action: string) => {
    const a = InputActions.find(action);
    // The prompt follows the device last used: a pad binding when on a pad.
    const pad = InputActions.lastDevice !== "keyboard" && InputActions.lastDevice !== "mouse";
    for (let b = 0; b < a.bindingCount; b++) {
      const path = a.bindingPath(b, a.bindingParts(b)[0] ?? "");
      if (path.startsWith("pad:") === pad) return a.bindingDisplayName(b, a.bindingParts(b)[0] ?? "");
    }
    return "?";
  };
  return (
    <box style={{ width: "100%", height: "100%" }}>
      <box style={{ position: "absolute", left: 16, bottom: 16, padding: "8px 12px", borderRadius: 8, backgroundColor: "rgba(10,14,20,0.75)", flexDirection: "column", gap: 4 }}>
        <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`${name("Player/Jump")} jump  ·  ${name("Player/Boost")} boost (twice: dash)  ·  hold Ctrl+${name("Player/Respawn")} respawn  ·  ${name("Player/Menu")} bindings  ·  last used: ${InputActions.lastDevice}`}</text>
        {!ui.menu && ui.message !== "" && <text style={{ color: "#f0c674", fontSize: 13 }}>{ui.message}</text>}
      </box>
      {ui.menu && (
        <box style={{ position: "absolute", left: "50%", top: 60, marginLeft: -300, width: 600, padding: 18, borderRadius: 12, backgroundColor: "rgba(16,22,32,0.94)", flexDirection: "column", gap: 10 }}>
          <text style={{ color: "#ffffff", fontSize: 20, fontWeight: 700 }}>Bindings</text>
          {["Player/Move", "Player/Jump", "Player/Boost", "Player/Menu"].map((n) => (
            <BindingButtons key={n} action={InputActions.find(n)} />
          ))}
          <text style={{ color: "#f0c674", fontSize: 13 }}>{ui.message}</text>
          <box className="row">
            <box className="key" onClick={resetAll}>
              <text>Reset to defaults</text>
            </box>
            <box className="key" onClick={() => openMenu(false)}>
              <text>Close (Esc)</text>
            </box>
          </box>
        </box>
      )}
    </box>
  );
}

createRoot().render(<Hud />);
