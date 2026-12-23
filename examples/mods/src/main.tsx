// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Content mods (`Mods`): the hero is data (`data/hero.json`), and each folder in `mods/` is a mod
// laid over the game's files. "Crimson armour" has its own `data/hero.json` (red); "Giant" has
// another (big and green) and is mounted after it, so it wins when both are on. Click a mod (or
// press 1 / 2) to turn it on or off: the hero is read again from whatever is mounted now, and the
// choice is remembered for the next start (`PlayerPrefs`). A game would also add Steam Workshop
// items' folders with `Mods.addFolder`. "Spinner" is a script mod (`mod.json` `script`, allowed by
// `scriptMods` in `project.json`): compiled at start in a sandbox, it adds a turning cube; turning
// it off takes effect at the next start.

class Hero extends Component {
  @property title = "";
  @property size = 1;
  @property color = Color.white;
}

interface ModEntry {
  id: string;
  name: string;
  version: string;
  description: string;
  enabled: boolean;
}

const ui = { title: "", mods: [] as ModEntry[] };
let refresh = () => {};
let reloadAsked = false;

class Stage extends Component {
  private body: GameObject | null = null;

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 3, 7) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1d2433") });
    cam.transform.lookAt(new Vector3(0, 1.2, 0));
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-50, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const floor = GameObject.createPrimitive("plane", {});
    floor.getComponent(MeshRenderer)!.material = new Material(Color.hex("#4d5a6b"), Color.black, 0.2);
    this.body = GameObject.createPrimitive("capsule", { position: new Vector3(0, 1, 0) });
    this.listMods();
    this.loadHero();
  }

  private listMods() {
    ui.mods = JSON.parse(Mods.list()) as ModEntry[];
    refresh();
  }

  /** Reads the hero again: from the mod that has it last, else the game. */
  private async loadHero() {
    DataAssets.unload("data/hero.json");
    const hero = (await DataAssets.load("data/hero.json")).getComponent(Hero);
    const body = this.body;
    if (!hero || !body) return;
    body.transform.localScale = new Vector3(hero.size * 0.8, hero.size, hero.size * 0.8);
    body.transform.position = new Vector3(0, hero.size, 0);
    body.getComponent(MeshRenderer)!.material = new Material(hero.color, Color.black, 0.4);
    ui.title = hero.title;
    refresh();
  }

  override onUpdate() {
    // The host mounts the new set once the call that asked for it returns: the hero is read
    // again on the frame after the click or key.
    if (reloadAsked) {
      reloadAsked = false;
      this.listMods();
      this.loadHero();
    }
    if (input.getKeyDown("Digit1")) toggle(0);
    if (input.getKeyDown("Digit2")) toggle(1);
  }
}

function toggle(i: number) {
  const m = ui.mods[i];
  if (!m) return;
  Mods.setEnabled(m.id, !m.enabled);
  reloadAsked = true;
}

// Hero is data: known to the loader, never put in the scene on its own.
register({ Hero }, { spawn: false });
register({ Stage });

function App() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "12px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.8)", flexDirection: "column", gap: 8, width: 320 }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Mods</text>
      <text style={{ color: "#f0c674", fontSize: 15 }}>{ui.title}</text>
      {ui.mods.map((m, i) => (
        <box key={m.id} onClick={() => toggle(i)} style={{ padding: 8, borderRadius: 8, backgroundColor: m.enabled ? "#2a9d8f" : "#2c3547", cursor: "pointer", flexDirection: "column", gap: 2 }}>
          <text style={{ color: "#ffffff", fontSize: 14 }}>{`${i + 1}  ${m.name} ${m.version}  ${m.enabled ? "on" : "off"}`}</text>
          <text style={{ color: "#c8d4e4", fontSize: 12 }}>{m.description}</text>
        </box>
      ))}
    </box>
  );
}

createRoot().render(<App />);
