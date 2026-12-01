// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Save games: walk the garden (WASD / arrows) and pick up gems. F1 / F2 / F3 save into a slot,
// 1 / 2 / 3 load it, N starts a new game, Delete clears every slot.
//
// A save (`SaveGame.save`) holds the scene: the player where it stood, its score (a `@property`),
// the gems still lying about, the camera and lights. Its data string holds what is not in the
// scene, here the play time as JSON (`SaveGame.data` after a load). The `Game` object is kept
// out of saves (`dontDestroyOnLoad`): it lives through every load.
//
// Saves are versioned. This game writes version 2 (`SaveGame.version`), where the play time is
// `playTime`; version 1 called it `time`. Slot 3 starts as a version 1 save, so loading it shows
// the migration: `versionOf` says how old it is, `read` gives its text, the game rewrites it and
// `loadText` loads the result.

/** The save version this build writes. */
const VERSION = 2;

/** What a save's data string holds (version 2). */
interface SaveData {
  playTime: number;
}

/** A gem: worth some points, turning in place. */
class Gem extends Component {
  @property points = 10;
  override onStart() {
    gems.push(this);
  }
  override onDestroy() {
    gems = gems.filter((g) => g !== this);
  }
  override onUpdate(dt: number) {
    this.transform.rotate(new Vector3(0, 90 * dt, 0));
  }
}

let gems: Gem[] = [];

/** The player: moves with the keys, picks up gems it touches. Its score is saved with it. */
class Player extends Component {
  @property score = 0;
  @property speed = 4;
  override onStart() {
    player = this;
  }
  override onDestroy() {
    if (player === this) player = null;
  }
  override onUpdate(dt: number) {
    let x = 0;
    let z = 0;
    if (input.getKey("KeyA") || input.getKey("ArrowLeft")) x -= 1;
    if (input.getKey("KeyD") || input.getKey("ArrowRight")) x += 1;
    if (input.getKey("KeyW") || input.getKey("ArrowUp")) z -= 1;
    if (input.getKey("KeyS") || input.getKey("ArrowDown")) z += 1;
    const move = new Vector3(x, 0, z);
    if (move.magnitude > 0) {
      const p = this.transform.position.add(move.normalized.scale(this.speed * dt));
      this.transform.position = new Vector3(Mathf.clamp(p.x, -7, 7), p.y, Mathf.clamp(p.z, -7, 7));
    }
    const at = this.transform.position;
    for (const g of gems.slice()) {
      const gp = g.transform.position;
      if (new Vector3(gp.x - at.x, 0, gp.z - at.z).magnitude < 0.8) {
        this.score += g.points;
        hud.last = `+${g.points}`;
        g.gameObject.destroy();
      }
    }
  }
}

let player: Player | null = null;

register({ Gem, Player }, { spawn: false });

const SLOTS = ["slot1", "slot2", "slot3"];
const hud = { playTime: 0, last: "" };
let refresh = () => {};

/** The empty scene a new game starts from. */
const EMPTY = '{"format":"platypus.scene","version":1,"name":"Garden","objects":[]}';

class Game extends Component {
  override onStart() {
    GameObject.dontDestroyOnLoad(this.gameObject);
    SaveGame.version = VERSION;
    this.build();
    this.seedOldSave();
  }

  /** The garden of a new game: camera, sun, lawn, player and a ring of gems. */
  private build() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 13, 9) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1d2a24") });
    cam.transform.lookAt(Vector3.zero);
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-55, 30, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const lawn = new GameObject("Lawn", { scale: Vector3.one.scale(1.6) });
    lawn.addComponent(MeshRenderer, { mesh: "plane", material: new Material(Color.hex("#3f6b45"), Color.black, 0.1) });

    const body = GameObject.createPrimitive("capsule", { position: new Vector3(0, 1, 0) });
    body.name = "Player";
    body.getComponent(MeshRenderer)!.material = new Material(Color.hex("#e8d9b0"), Color.black, 0.4);
    body.addComponent(Player);

    for (let i = 0; i < 12; i++) {
      const a = (i / 12) * Math.PI * 2;
      const r = i % 2 === 0 ? 5.5 : 3.5;
      const rare = i % 4 === 0;
      const gem = GameObject.createPrimitive("cube", {
        position: new Vector3(Math.cos(a) * r, 0.5, Math.sin(a) * r),
        rotation: Quaternion.euler(45, 0, 45),
        scale: Vector3.one.scale(rare ? 0.55 : 0.4),
      });
      gem.name = rare ? "Ruby" : "Emerald";
      const color = rare ? Color.hex("#e0405a") : Color.hex("#3fd68a");
      gem.getComponent(MeshRenderer)!.material = new Material(color, new Color(color.r * 0.4, color.g * 0.4, color.b * 0.4, 1), 0.9);
      gem.addComponent(Gem, { points: rare ? 50 : 10 });
    }
  }

  /** Slot 3 starts as a save an older build wrote (version 1: the play time was `time`). */
  private seedOldSave() {
    if (SaveGame.exists("slot3")) return;
    SaveGame.version = 1;
    SaveGame.save("slot3", '{"time":95}');
    SaveGame.version = VERSION;
  }

  override onUpdate(dt: number) {
    hud.playTime += dt;
    for (let i = 0; i < SLOTS.length; i++) {
      if (input.getKeyDown(`F${i + 1}`)) this.save(SLOTS[i]!);
      if (input.getKeyDown(`Digit${i + 1}`)) this.load(SLOTS[i]!);
    }
    if (input.getKeyDown("KeyN")) this.newGame();
    if (input.getKeyDown("Delete")) {
      for (const slot of SaveGame.slots()) SaveGame.delete(slot);
      hud.last = "every slot cleared";
    }
    refresh();
  }

  private save(slot: string) {
    const data: SaveData = { playTime: hud.playTime };
    hud.last = SaveGame.save(slot, JSON.stringify(data)) ? `saved ${slot}` : `could not save ${slot}`;
  }

  private load(slot: string) {
    const from = SaveGame.versionOf(slot);
    if (from === 0) {
      hud.last = `${slot} is empty`;
      return;
    }
    const loaded = from < VERSION ? SaveGame.loadText(migrate(SaveGame.read(slot), from)) : SaveGame.load(slot);
    if (!loaded) {
      hud.last = `could not load ${slot}`;
      return;
    }
    hud.playTime = (JSON.parse(SaveGame.data) as SaveData).playTime;
    hud.last = from < VERSION ? `loaded ${slot} (migrated from version ${from})` : `loaded ${slot}`;
  }

  private newGame() {
    SceneManager.loadScene(EMPTY);
    hud.playTime = 0;
    this.build();
    hud.last = "new game";
  }
}

/** A save's text brought up to this build's version. */
function migrate(text: string, from: number): string {
  // Version 1 called the play time `time`. The data string sits inside the save's JSON, so its
  // quotes are escaped there.
  if (from < 2) text = text.split('\\"time\\"').join('\\"playTime\\"');
  return text;
}

register({ Game });

function minutes(seconds: number): string {
  const s = Math.floor(seconds);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** A slot's line: empty, or its version and how long ago it was saved. */
function slotLine(slot: string, i: number): string {
  const version = SaveGame.versionOf(slot);
  if (version === 0) return `${i + 1}  empty`;
  const ago = Math.max(0, Math.round(Date.now() / 1000 - SaveGame.savedAt(slot)));
  return `${i + 1}  version ${version}, saved ${ago < 60 ? `${ago} s` : `${Math.round(ago / 60)} min`} ago`;
}

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((t) => t + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,16,12,0.8)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Save games</text>
      <text style={{ color: "#c8e4d0", fontSize: 13 }}>{`score ${player ? player.score : 0}  ·  ${gems.length} gems left  ·  played ${minutes(hud.playTime)}`}</text>
      {SLOTS.map((slot, i) => (
        <text key={slot} style={{ color: "#a9c4b2", fontSize: 13 }}>
          {slotLine(slot, i)}
        </text>
      ))}
      <text style={{ color: "#f0c674", fontSize: 12 }}>{hud.last}</text>
      <text style={{ color: "#8fa898", fontSize: 12 }}>WASD move · F1-F3 save · 1-3 load · N new game · Del clear</text>
    </box>
  );
}

createRoot().render(<Hud />);
