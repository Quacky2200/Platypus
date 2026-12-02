// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Adaptive music (`Music`) and a master limiter. Two sections at 120 bpm: "explore" (pads, bass,
// an arpeggio and drums, the last two silent at first) and "fight" (stabs, bass, a lead, drums).
// 1 / 2 switch sections: the new one starts on the next bar, every stem on the same beat, the
// old one fading out from there. Q W E R bring the playing section's stems in and out (a stem's
// level carries over to the other section's stem of the same name). Space sets off a pile of
// explosions far past full scale; the master limiter (`audio.setMasterLimiter`, L toggles it)
// holds the mix under -1 dB, and the meter shows how hard it is pulling. The stems are
// synthesised by `tools/make_stems.rs`.

import "./main.css";

const STEMS: Record<string, string[]> = {
  explore: ["pads", "bass", "arp", "drums"],
  fight: ["stabs", "bass", "lead", "drums"],
};
const KEYS = ["Q", "W", "E", "R"];
const file = (name: string) => `assets/music/${name}.wav`;

const music = Music.create(120, { beatsPerBar: 4 });
for (const name of STEMS.explore) {
  // Arpeggio and drums wait to be brought in.
  music.addStem("explore", name, file(`explore-${name}`), { volume: name === "arp" || name === "drums" ? 0 : 1 });
}
for (const name of STEMS.fight) music.addStem("fight", name, file(`fight-${name}`));
music.play("explore");

// Explosions on their own bus; the limiter sits on the master, after everything.
const sfx = audio.createBus({ volume: 1, effects: true });
const boom = audio.load(file("boom"));
let limiter = true;
audio.setMasterLimiter({ ceiling: -1 });

const ui = { section: "explore", pending: "", flash: 0 };
let refresh = () => {};

function switchTo(section: string) {
  if (section === music.section) return;
  music.play(section, { at: "bar", fade: 0.4 });
  ui.pending = section;
  refresh();
}

function toggleStem(i: number) {
  const name = STEMS[ui.section][i];
  if (name === undefined) return;
  music.setStemVolume(name, music.stemVolume(name) > 0.5 ? 0 : 1, { fade: 0.5 });
  refresh();
}

function explode() {
  // Four at once, each louder than full scale: without the limiter the sum clips hard.
  for (let i = 0; i < 4; i++) boom.play({ volume: 1.8, rate: 0.75 + i * 0.12, bus: sfx });
  ui.flash = 1;
}

function toggleLimiter() {
  limiter = !limiter;
  if (limiter) audio.setMasterLimiter({ ceiling: -1 });
  else audio.removeMasterLimiter();
  refresh();
}

// The new section is heard from the bar it starts on.
music.onBar(() => {
  if (ui.pending !== "") {
    ui.section = ui.pending;
    ui.pending = "";
  }
  refresh();
});
music.onBeat(() => refresh());

class Keys extends Component {
  override onUpdate(dt: number) {
    if (input.getKeyDown("Digit1")) switchTo("explore");
    if (input.getKeyDown("Digit2")) switchTo("fight");
    KEYS.forEach((k, i) => {
      if (input.getKeyDown(`Key${k}`)) toggleStem(i);
    });
    if (input.getKeyDown("Space")) explode();
    if (input.getKeyDown("KeyL")) toggleLimiter();
    ui.flash = Math.max(0, ui.flash - dt * 2);
    refresh();
  }
}

register({ Keys });

function Beats() {
  const lit = music.beatInBar;
  const dots = [0, 1, 2, 3].map((i) => (
    <box key={i} className={i === lit ? "dot on" : i === 0 ? "dot first" : "dot"} />
  ));
  return <box style={{ flexDirection: "row", gap: 10, alignItems: "center" }}>{dots}</box>;
}

function Meter() {
  // 0 to -12 dB of gain reduction as a bar.
  const db = audio.masterGainReduction;
  const width = Math.min(1, -db / 12) * 240;
  return (
    <box style={{ flexDirection: "column", gap: 6, alignItems: "center" }}>
      <text className="label">{limiter ? "Master limiter on (-1 dB)" : "Master limiter off"}</text>
      <box className="meter">
        <box style={{ width, height: "100%", backgroundColor: "#e76f51", borderRadius: 4 }} />
      </box>
      <text className="small">{db > -0.05 ? "0.0 dB" : `${db.toFixed(1)} dB`}</text>
    </box>
  );
}

function App() {
  const [, setTick] = useState(0);
  useEffect(() => {
    refresh = () => setTick((n) => n + 1);
  }, []);
  const stems = STEMS[ui.section];
  const flash = Math.round(ui.flash * 120);
  return (
    <box className="page" style={{ backgroundColor: `rgb(${29 + flash}, ${36 + flash / 3}, ${51})` }}>
      <text className="title">Music</text>
      <text className="small">{`bar ${music.bar + 1}  ·  ${music.bpm} bpm`}</text>
      <Beats />
      <box style={{ flexDirection: "row", gap: 10 }}>
        {["explore", "fight"].map((s, i) => (
          <box key={s} className={ui.section === s ? "btn on" : ui.pending === s ? "btn waiting" : "btn"} onClick={() => switchTo(s)}>
            <text className="btn-text">{`${i + 1}  ${s}`}</text>
          </box>
        ))}
      </box>
      <text className="small">{ui.pending !== "" ? `${ui.pending} starts on the next bar` : " "}</text>
      <box style={{ flexDirection: "row", gap: 8 }}>
        {stems.map((name, i) => (
          <box key={`${ui.section}-${name}`} className={music.stemVolume(name) > 0.5 ? "btn stem on" : "btn stem"} onClick={() => toggleStem(i)}>
            <text className="btn-text">{`${KEYS[i]}  ${name}`}</text>
          </box>
        ))}
      </box>
      <box style={{ flexDirection: "row", gap: 10, marginTop: 10 }}>
        <box className="btn boom" onClick={() => explode()}>
          <text className="btn-text">Space  boom</text>
        </box>
        <box className={limiter ? "btn on" : "btn"} onClick={() => toggleLimiter()}>
          <text className="btn-text">L  limiter</text>
        </box>
      </box>
      <Meter />
    </box>
  );
}

createRoot().render(<App />);
