// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Data assets: the weapons and enemies of this little arena are not in the code but in files
// (`data/*.json`, prefab files holding one `Weapon` or `EnemyKind` component). They are
// loaded once with `DataAssets.load`, shared by every enemy that uses them, and change by editing
// the files; an enemy kind names the weapon it is weak to by that weapon's file (`{ "$data": path }`).
// Keys: 1 / 2 pick a weapon, Space hits the nearest enemy, R spawns a new wave, F5 saves
// and F9 loads. A save holds only the game's own data (`SaveGame.saveData`): the wave, the weapon and
// each enemy's kind, health and place, as JSON; loading rebuilds the arena from it.

/** One enemy in a save. */
interface SavedEnemy {
  kind: number;
  health: number;
  x: number;
  z: number;
}

/** The arena in a save. */
interface Saved {
  wave: number;
  weapon: number;
  enemies: SavedEnemy[];
}

const SLOT = "arena";

/** A weapon's numbers, as data. */
class Weapon extends Component {
  @property title = "";
  @property damage = 10;
  @property cooldown = 1;
  @property color = Color.white;
}

/** A kind of enemy, as data: every enemy of the kind points at the same one. */
class EnemyKind extends Component {
  @property title = "";
  @property health = 100;
  @property speed = 1;
  @property size = 1;
  @property color = Color.white;
  /** The weapon it takes double damage from: another data asset, named in its file by path
   * (`"weakTo": { "$data": "data/hammer.json" }`), loaded with it and the same object as the
   * weapon list's. */
  @property weakTo: Weapon | null = null;
}

register({ Weapon, EnemyKind }, { spawn: false });

/** One enemy in the arena: its own health, everything else from its kind. */
class Enemy extends Component {
  kind: EnemyKind | null = null;
  health = 0;

  override onUpdate(dt: number) {
    const kind = this.kind;
    if (!kind) return;
    // Walk towards the middle, where the player stands.
    const p = this.transform.position;
    const to = Vector3.zero.sub(new Vector3(p.x, 0, p.z));
    if (to.magnitude > 1.5) {
      this.transform.position = p.add(to.normalized.scale(kind.speed * dt));
    }
  }
}

const hud = { weapons: [] as Weapon[], current: 0, enemies: 0, last: "", wave: 0 };
let refresh = () => {};

class Arena extends Component {
  private kinds: EnemyKind[] = [];
  private enemies: Enemy[] = [];
  private ready = 0;

  override onStart() {
    const cam = new GameObject("Main Camera", { position: new Vector3(0, 12, 10) });
    cam.addComponent(Camera, { fieldOfView: 50, backgroundColor: Color.hex("#1f2630") });
    cam.transform.lookAt(Vector3.zero);
    const sun = new GameObject("Sun", { rotation: Quaternion.euler(-55, 25, 0) });
    sun.addComponent(Light, { type: "directional", intensity: 1.1, shadows: "soft" });
    const floor = new GameObject("Floor", { scale: Vector3.one.scale(2) });
    floor.addComponent(MeshRenderer, { mesh: "plane", material: new Material(Color.hex("#4d5a6b"), Color.black, 0.2) });
    this.load();
  }

  private async load() {
    for (const path of ["data/sword.json", "data/hammer.json"]) {
      const weapon = (await DataAssets.load(path)).getComponent(Weapon);
      if (weapon) hud.weapons.push(weapon);
    }
    for (const path of ["data/slime.json", "data/golem.json"]) {
      const kind = (await DataAssets.load(path)).getComponent(EnemyKind);
      if (kind) this.kinds.push(kind);
    }
    // Loading again gives the same object: nothing is read twice.
    const again = (await DataAssets.load("data/sword.json")).getComponent(Weapon);
    hud.last = again === hud.weapons[0] ? "data loaded (shared)" : "data loaded";
    this.wave();
    refresh();
  }

  private wave() {
    hud.wave++;
    for (let i = 0; i < 8; i++) {
      const kind = this.kinds[i % this.kinds.length];
      if (!kind) return;
      const a = (i / 8) * Math.PI * 2 + hud.wave;
      this.spawn(kind, kind.health, Math.cos(a) * 7, Math.sin(a) * 7);
    }
    hud.enemies = this.enemies.length;
  }

  private spawn(kind: EnemyKind, health: number, x: number, z: number) {
    const go = GameObject.createPrimitive("cube", {
      position: new Vector3(x, kind.size / 2, z),
      scale: Vector3.one.scale(kind.size),
    });
    go.getComponent(MeshRenderer)!.material = new Material(kind.color, Color.black, 0.4);
    const e = go.addComponent(Enemy);
    e.kind = kind;
    e.health = health;
    this.enemies.push(e);
  }

  /** Writes the arena into the save slot as JSON (no scenes: the arena is rebuilt from it). */
  private save() {
    const saved: Saved = { wave: hud.wave, weapon: hud.current, enemies: [] };
    for (const e of this.enemies) {
      const p = e.transform.position;
      saved.enemies.push({ kind: e.kind ? this.kinds.indexOf(e.kind) : 0, health: e.health, x: p.x, z: p.z });
    }
    hud.last = SaveGame.saveData(SLOT, JSON.stringify(saved)) ? `saved wave ${hud.wave}` : "could not save";
  }

  /** Puts the arena back as the save slot has it. */
  private restore() {
    if (!SaveGame.load(SLOT)) {
      hud.last = "no save yet (F5 saves)";
      return;
    }
    const saved = JSON.parse(SaveGame.data) as Saved;
    for (const e of this.enemies) e.gameObject.destroy();
    this.enemies = [];
    hud.wave = saved.wave;
    hud.current = Math.min(saved.weapon, hud.weapons.length - 1);
    for (const s of saved.enemies) {
      const kind = this.kinds[s.kind];
      if (kind) this.spawn(kind, s.health, s.x, s.z);
    }
    hud.enemies = this.enemies.length;
    hud.last = `loaded wave ${hud.wave}`;
  }

  override onUpdate(dt: number) {
    this.ready = Math.max(0, this.ready - dt);
    if (input.getKeyDown("Digit1")) hud.current = 0;
    if (input.getKeyDown("Digit2")) hud.current = Math.min(1, hud.weapons.length - 1);
    if (input.getKeyDown("KeyR")) this.wave();
    if (input.getKeyDown("F5")) this.save();
    if (input.getKeyDown("F9") && this.kinds.length > 0) this.restore();
    const weapon = hud.weapons[hud.current];
    if (weapon && this.ready === 0 && input.getKeyDown("Space")) this.hit(weapon);
    refresh();
  }

  /** Hits the nearest enemy with the weapon's damage, then waits its cooldown. */
  private hit(weapon: Weapon) {
    let best: Enemy | null = null;
    let bestDistance = Infinity;
    for (const e of this.enemies) {
      const d = e.transform.position.magnitude;
      if (d < bestDistance) {
        best = e;
        bestDistance = d;
      }
    }
    if (!best) return;
    const kind = best.kind;
    // The kind's weakness is the very same weapon object: data assets are shared.
    const weak = kind !== null && kind.weakTo === weapon;
    const damage = weak ? weapon.damage * 2 : weapon.damage;
    best.health -= damage;
    this.ready = weapon.cooldown;
    hud.last = `${weapon.title} hits ${kind ? kind.title : "?"} for ${damage}${weak ? " (weak to it)" : ""}`;
    if (best.health <= 0) {
      best.gameObject.destroy();
      this.enemies = this.enemies.filter((e) => e !== best);
      hud.last += " (defeated)";
    }
    hud.enemies = this.enemies.length;
  }
}

register({ Arena });

function Hud() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((t) => t + 1);
  }, []);
  return (
    <box style={{ position: "absolute", left: 16, top: 16, padding: "10px 14px", borderRadius: 10, backgroundColor: "rgba(10,14,20,0.78)", flexDirection: "column", gap: 4, pointerEvents: "none" }}>
      <text style={{ color: "#ffffff", fontSize: 18, fontWeight: 700 }}>Data assets</text>
      {hud.weapons.map((w, i) => (
        <text key={w.title} style={{ color: i === hud.current ? "#f0c674" : "#c8d4e4", fontSize: 13 }}>
          {`${i + 1}  ${w.title}: ${w.damage} damage, ${w.cooldown} s`}
        </text>
      ))}
      <text style={{ color: "#c8d4e4", fontSize: 13 }}>{`wave ${hud.wave}  ·  ${hud.enemies} enemies  ·  ${DataAssets.loaded().length} data assets`}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>{hud.last}</text>
      <text style={{ color: "#8f9bb0", fontSize: 12 }}>1 / 2 weapon · Space hit · R new wave · F5 save · F9 load</text>
    </box>
  );
}

createRoot().render(<Hud />);
