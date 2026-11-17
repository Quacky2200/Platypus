// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Net voice: voice chat between the players of a `Network` session, with a microphone picker.
// One window hosts (`Host`, a QUIC server on port 7800), others join it by address; everyone hears
// everyone (the server relays what each player says). `Voice.start()` opens the chosen microphone;
// the level meter, the talking dots and each player's volume are all the `Voice` API.
//
// Two windows on one machine: start the app twice, Host in one, Join `127.0.0.1:7800` in the other
// (use headphones, there is no echo cancellation). A WebRTC or Steam game puts `webrtc:<id>` or
// `steam:<id>` in the address instead (`docs/multiplayer.md`, "Voice chat").

const SEP = "\u001f";
const PORT = 7800;

const BG = "#161a22";
const PANEL = "#1f2530";
const TEXT = "#e8ecf4";
const SOFT = "#8c96aa";
const GREEN = "#3ddc84";
const BLUE = "#4b8cff";
const RED = "#e5484d";

type Phase = "menu" | "starting" | "hosting" | "connecting" | "connected";

/** Everything the screen shows; `tick` below keeps it current. */
const app = {
  phase: "menu" as Phase,
  name: "Player",
  address: `127.0.0.1:${PORT}`,
  error: "",
  me: -1,
  volume: new Map<number, number>(),
  muted: new Map<number, number>(),
  micMuted: false,
  pushToTalk: false,
  talking: false,
  listeners: [] as Array<() => void>,
};

function notify() {
  for (const l of app.listeners) l();
}

function host() {
  app.error = "";
  app.phase = "starting";
  Network.setLocalName(app.name);
  Network.startServer(PORT, 8, 30);
  notify();
}

function join() {
  app.error = "";
  app.phase = "connecting";
  Network.connect(app.address, app.name);
  notify();
}

function leave() {
  Network.disconnect();
  Voice.stop();
  app.phase = "menu";
  app.me = -1;
  notify();
}

/** What `Network.takeEvents` says, one event per line, fields apart by `SEP`. */
function handleEvents() {
  const text = Network.takeEvents();
  if (text === "") return;
  for (const line of text.split("\n")) {
    const f = line.split(SEP);
    const kind = f[0];
    console.log(`event ${line.split(SEP).join(" | ")}`);
    if (kind === "listening") {
      app.phase = "hosting";
      app.me = 0;
      Voice.start();
    } else if (kind === "connected") {
      app.phase = "connected";
      app.me = parseFloat(f[1] ?? "-1");
      Voice.start();
    } else if (kind === "rejected" || kind === "error" || kind === "disconnected") {
      app.error = `${kind}: ${f.slice(1).join(" ")}`;
      // Stop trying (a client that never reached the server would otherwise keep going).
      Network.disconnect();
      Voice.stop();
      app.phase = "menu";
    }
  }
}

/** Every 50 ms: the network, then the controls the player set (applied each time: they hold). */
let lastRoster = "";
function tick() {
  handleEvents();
  const roster = Voice.players().map((id) => `${id}=${Voice.playerName(id)}`).join(", ");
  if (roster !== lastRoster) {
    lastRoster = roster;
    console.log(`players: ${roster}`);
  }
  Voice.setMuted(app.micMuted);
  Voice.setTransmit(!app.pushToTalk || app.talking);
  for (const [id, v] of app.volume) Voice.setVolume(id, v);
  for (const [id, m] of app.muted) Voice.setPlayerMuted(id, m === 1);
  notify();
}

Voice.refreshDevices();
// `-- --host` / `-- --join <address>` start a session without the menu (scripted runs).
if (Application.args.includes("--host")) {
  app.name = "Host";
  host();
} else if (Application.args.includes("--join")) {
  app.name = "Guest";
  app.address = Application.args[Application.args.indexOf("--join") + 1] ?? app.address;
  join();
}
setInterval(tick, 50);

function Button(props: { label: string; onClick: () => void; primary?: boolean; small?: boolean; active?: boolean }) {
  return (
    <box
      onClick={props.onClick}
      style={{
        padding: props.small ? "4px 10px" : "9px 18px",
        borderRadius: 8,
        backgroundColor: props.primary ? BLUE : props.active ? GREEN : "rgba(255, 255, 255, 0.1)",
        cursor: "pointer",
        alignItems: "center",
      }}
    >
      <text style={{ color: props.active ? "#0b1410" : TEXT, fontSize: props.small ? 12 : 14, fontWeight: 600 }}>{props.label}</text>
    </box>
  );
}

function Field(props: { value: string; onChange: (v: string) => void; width: number }) {
  return (
    <input
      value={props.value}
      onChange={(e) => props.onChange(e.target.value ?? "")}
      style={{ padding: "8px 10px", borderRadius: 6, backgroundColor: "#0f131a", color: TEXT, fontSize: 14, width: props.width }}
    />
  );
}

function Card(props: { title: string; children?: ReactNode }) {
  return (
    <box style={{ padding: 16, gap: 10, borderRadius: 12, backgroundColor: PANEL, flexDirection: "column", alignItems: "stretch" }}>
      <text style={{ color: SOFT, fontSize: 12, fontWeight: 700 }}>{props.title}</text>
      {props.children}
    </box>
  );
}

function Menu() {
  const [name, setName] = useState(app.name);
  const [address, setAddress] = useState(app.address);
  const go = (fn: () => void) => {
    app.name = name.trim() || "Player";
    app.address = address.trim() || `127.0.0.1:${PORT}`;
    fn();
  };
  return (
    <Card title="SESSION">
      <text style={{ color: SOFT, fontSize: 12 }}>Your name</text>
      <Field value={name} onChange={setName} width={260} />
      <text style={{ color: SOFT, fontSize: 12 }}>Server address</text>
      <Field value={address} onChange={setAddress} width={260} />
      <box style={{ flexDirection: "row", gap: 10, marginTop: 4 }}>
        <Button primary label="Host" onClick={() => go(host)} />
        <Button label="Join" onClick={() => go(join)} />
      </box>
      {app.error !== "" && <text style={{ color: RED, fontSize: 13, maxWidth: 300 }}>{app.error}</text>}
    </Card>
  );
}

/** The microphone: which one, and how loud it is now. */
function Microphone() {
  const devices = Voice.inputDevices();
  const chosen = Voice.inputName();
  const level = Math.min(1, Voice.inputLevel() * 4);
  const row = (label: string, value: string) => (
    <box
      key={label}
      onClick={() => Voice.setInput(value)}
      style={{
        padding: "6px 10px",
        borderRadius: 6,
        cursor: "pointer",
        backgroundColor: chosen === value ? "rgba(75, 140, 255, 0.28)" : "rgba(255, 255, 255, 0.05)",
        flexDirection: "row",
        gap: 8,
        alignItems: "center",
      }}
    >
      <box style={{ width: 8, height: 8, borderRadius: 4, backgroundColor: chosen === value ? BLUE : "rgba(255,255,255,0.2)" }} />
      <text style={{ color: TEXT, fontSize: 13 }}>{label}</text>
    </box>
  );
  return (
    <Card title="MICROPHONE">
      <box style={{ flexDirection: "column", gap: 4 }}>
        {row("System default", "")}
        {devices.map((d) => row(d, d))}
      </box>
      <box style={{ flexDirection: "row", gap: 8, alignItems: "center" }}>
        <Button small label="Refresh list" onClick={() => Voice.refreshDevices()} />
        <text style={{ color: SOFT, fontSize: 12 }}>{devices.length === 0 ? "no microphones found" : `${devices.length} found`}</text>
      </box>
      <text style={{ color: SOFT, fontSize: 12 }}>Level</text>
      <box style={{ width: "100%", height: 10, borderRadius: 5, backgroundColor: "rgba(255, 255, 255, 0.1)" }}>
        <box style={{ width: `${Math.round(level * 100)}%`, height: 10, borderRadius: 5, backgroundColor: level > 0.85 ? RED : GREEN }} />
      </box>
      {!Voice.isActive() && <text style={{ color: SOFT, fontSize: 12 }}>The level moves once you are in a session.</text>}
      {Voice.lastError() !== "" && <text style={{ color: RED, fontSize: 13 }}>{Voice.lastError()}</text>}
    </Card>
  );
}

function Controls() {
  return (
    <Card title="YOUR VOICE">
      <box style={{ flexDirection: "row", gap: 8, flexWrap: "wrap" }}>
        <Button
          label={app.micMuted ? "Muted" : "Mic open"}
          active={!app.micMuted}
          onClick={() => {
            app.micMuted = !app.micMuted;
            notify();
          }}
        />
        <Button
          label={app.pushToTalk ? "Push to talk" : "Always on"}
          onClick={() => {
            app.pushToTalk = !app.pushToTalk;
            app.talking = false;
            notify();
          }}
        />
        {app.pushToTalk && (
          <box
            onMouseDown={() => {
              app.talking = true;
              notify();
            }}
            onMouseUp={() => {
              app.talking = false;
              notify();
            }}
            style={{ padding: "9px 18px", borderRadius: 8, cursor: "pointer", backgroundColor: app.talking ? GREEN : "rgba(255,255,255,0.1)" }}
          >
            <text style={{ color: app.talking ? "#0b1410" : TEXT, fontSize: 14, fontWeight: 600 }}>Hold to talk</text>
          </box>
        )}
      </box>
    </Card>
  );
}

/** Who can be heard: you, and everyone the server says is in the game. */
function People() {
  const ids = new Set<number>(Voice.players());
  if (app.me >= 0) ids.add(app.me);
  const list = [...ids].sort((a, b) => a - b);
  return (
    <Card title="PLAYERS">
      {list.map((id) => {
        const me = id === app.me;
        const speaking = me ? Voice.isSelfSpeaking() : Voice.isSpeaking(id);
        const vol = app.volume.get(id) ?? 1;
        const muted = (app.muted.get(id) ?? 0) === 1;
        const name = me ? app.name : Voice.playerName(id) || `Player ${id}`;
        return (
          <box key={id} style={{ flexDirection: "row", gap: 10, alignItems: "center", padding: "4px 0" }}>
            <box style={{ width: 12, height: 12, borderRadius: 6, backgroundColor: speaking ? GREEN : "rgba(255,255,255,0.15)" }} />
            <text style={{ color: me ? BLUE : TEXT, fontSize: 15, width: 150, fontWeight: me ? 700 : 400 }}>{me ? `${name} (you)` : name}</text>
            {!me && (
              <box style={{ flexDirection: "row", gap: 6, alignItems: "center" }}>
                <Button
                  small
                  label="-"
                  onClick={() => {
                    app.volume.set(id, Math.max(0, Math.round((vol - 0.1) * 10) / 10));
                    notify();
                  }}
                />
                <text style={{ color: SOFT, fontSize: 13, width: 44 }}>{`${Math.round(vol * 100)}%`}</text>
                <Button
                  small
                  label="+"
                  onClick={() => {
                    app.volume.set(id, Math.min(2, Math.round((vol + 0.1) * 10) / 10));
                    notify();
                  }}
                />
                <Button
                  small
                  label={muted ? "Unmute" : "Mute"}
                  onClick={() => {
                    app.muted.set(id, muted ? 0 : 1);
                    notify();
                  }}
                />
              </box>
            )}
          </box>
        );
      })}
      {list.length <= 1 && <text style={{ color: SOFT, fontSize: 13 }}>Nobody else yet. Join from another window.</text>}
    </Card>
  );
}

function Screen() {
  const [, setTick] = useState(0);
  useEffect(() => {
    const l = () => setTick((t) => t + 1);
    app.listeners.push(l);
    return () => {
      app.listeners = app.listeners.filter((x) => x !== l);
    };
  }, []);
  const inSession = app.phase === "hosting" || app.phase === "connected";
  const status =
    app.phase === "hosting" ? `Hosting on port ${PORT}`
    : app.phase === "connected" ? `Connected to ${app.address}`
    : app.phase === "starting" || app.phase === "connecting" ? "Connecting..."
    : "Not in a session";
  return (
    <box style={{ width: "100%", height: "100%", backgroundColor: BG, padding: 24, gap: 14, flexDirection: "column", overflow: "auto" }}>
      <box style={{ flexDirection: "row", gap: 14, alignItems: "center" }}>
        <text style={{ color: TEXT, fontSize: 26, fontWeight: 700 }}>Net voice</text>
        <text style={{ color: inSession ? GREEN : SOFT, fontSize: 14 }}>{status}</text>
        {app.phase !== "menu" && <Button small label="Leave" onClick={leave} />}
      </box>
      <box style={{ flexDirection: "row", gap: 14, alignItems: "flex-start", flexWrap: "wrap" }}>
        <box style={{ width: 360, gap: 14, flexDirection: "column", alignItems: "stretch" }}>
          {app.phase === "menu" ? <Menu /> : <Controls />}
          <Microphone />
        </box>
        <box style={{ width: 480, gap: 14, flexDirection: "column", alignItems: "stretch" }}>
          {inSession && <People />}
          {!inSession && <text style={{ color: SOFT, fontSize: 13, maxWidth: 440 }}>Host in one window and join from another, or join a friend's address. Everyone in the session hears everyone. Use headphones: there is no echo cancellation.</text>}
        </box>
      </box>
    </box>
  );
}

createRoot().render(<Screen />);
