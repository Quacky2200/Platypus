// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The `Steam` namespace: rich presence, an achievement, a lobby you create and search for, a
// leaderboard (post a score, read the top five) and a Steam Cloud file.
// Nothing runs until you press a button, and Steam stays off until `project.json` has your own app
// id: add  "steam": { "appId": 123456 }  (never another game's id: lobbies and searches would
// meet that game's real players). Without Steam every call does nothing.

const ACHIEVEMENT = "ACH_EXAMPLE";
const BOARD = "EXAMPLE_SCORES";

interface ScoreEntry {
  rank: number;
  score: number;
  userId: string;
  name: string;
}

function Button(props: { label: string; onClick: () => void }) {
  return (
    <box
      onClick={props.onClick}
      style={{ padding: 10, margin: 4, backgroundColor: "#335", borderRadius: 6, cursor: "pointer" }}
    >
      <text style={{ color: "white", fontSize: 16 }}>{props.label}</text>
    </box>
  );
}

function Line(props: { text: string }) {
  return <text style={{ color: "#ccd", fontSize: 16, margin: 2 }}>{props.text}</text>;
}

function App() {
  const [tick, setTick] = useState(0);
  const [note, setNote] = useState("");
  const [top, setTop] = useState<string[]>([]);

  useEffect(() => {
    const id = setInterval(() => setTick((t) => t + 1), 250);
    return () => clearInterval(id);
  }, []);
  void tick;

  const lobby = JSON.parse(Steam.lobby());
  const found = JSON.parse(Steam.lobbies());

  return (
    <box style={{ padding: 24, backgroundColor: "#112", width: "100%", height: "100%", flexDirection: "column" }}>
      <text style={{ color: "white", fontSize: 24, marginBottom: 12 }}>Steam</text>
      <Line
        text={
          Steam.isAvailable()
            ? `connected as app ${Steam.appId()}, player ${Steam.userName()} (${Steam.userId()})`
            : 'Steam is off: add "steam": { "appId": <your app id> } to project.json'
        }
      />
      <Line text={`${ACHIEVEMENT}: ${Steam.isAchievementUnlocked(ACHIEVEMENT) ? "unlocked" : "locked"}`} />
      <Line text={`lobby: ${Steam.lobbyStatus()} ${lobby.id} members: ${lobby.members.length} ${lobby.error}`} />
      <Line text={`search: ${Steam.searchStatus()} found: ${found.length}`} />
      <Line text={note} />
      <box style={{ flexDirection: "row", marginTop: 12 }}>
        <Button
          label="Set presence"
          onClick={() => setNote(`presence: ${Steam.setRichPresence("status", "Pressed a button")}`)}
        />
        <Button
          label="Unlock achievement"
          onClick={() => setNote(`unlock ${ACHIEVEMENT}: ${Steam.unlockAchievement(ACHIEVEMENT)}`)}
        />
        <Button
          label="Create private lobby"
          onClick={() => {
            Steam.createLobby("private", 4);
            setNote("creating a lobby");
          }}
        />
        <Button
          label="Find lobbies"
          onClick={() => {
            Steam.findLobbies();
            setNote("searching");
          }}
        />
        <Button label="Leave lobby" onClick={() => Steam.leaveLobby()} />
      </box>
      <Line text={`cloud: ${Steam.cloudEnabled ? "on" : "off"}, files: ${Steam.cloudFiles()}`} />
      {top.map((line, i) => (
        <Line key={i} text={line} />
      ))}
      <box style={{ flexDirection: "row", marginTop: 12 }}>
        <Button
          label="Post a score"
          onClick={async () => {
            const score = Math.floor(Math.random() * 1000);
            try {
              // The board is made the first time (highest first); a worse score keeps the best.
              const r = JSON.parse(await Steam.uploadScore(BOARD, score, { keepBest: true }));
              setNote(`posted ${score}: rank ${r.rank} (was ${r.previousRank}), ${r.changed ? "a new best" : "not your best"}`);
            } catch (e) {
              setNote(`could not post: ${e}`);
            }
          }}
        />
        <Button
          label="Top 5"
          onClick={async () => {
            try {
              const entries = JSON.parse(await Steam.downloadScores(BOARD, { range: "global", start: 1, end: 5 })) as ScoreEntry[];
              setTop(entries.map((e) => `#${e.rank} ${e.name}: ${e.score}`));
            } catch (e) {
              setNote(`could not download: ${e}`);
            }
          }}
        />
        <Button
          label="Cloud save"
          onClick={() => setNote(`saved: ${Steam.cloudWrite("example-save.json", JSON.stringify({ savedAt: Date.now() }))}`)}
        />
        <Button label="Cloud load" onClick={() => setNote(`loaded: ${Steam.cloudRead("example-save.json")}`)} />
      </box>
    </box>
  );
}

createRoot().render(<App />);
