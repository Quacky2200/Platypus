# Steam (`platypus_steam`, `Steam`)

How to make a Platypus game a Steam game: the app id (so Steam shows the game as running), rich presence, achievements
and stats, and matchmaking lobbies. Code: the script namespace
([steam.rs](../crates/platypus_engine_api/src/steam.rs)), the real backend and its library loader
([lib.rs](../crates/platypus_steam/src/lib.rs), [api.rs](../crates/platypus_steam/src/api.rs)), the app glue
([steam_host.rs](../crates/platypus_app/src/steam_host.rs)), the `project.json` section
([project.rs](../crates/platypus_core/src/project.rs)) and the packaging step
([steam.rs](../tools/platypus_build/src/steam.rs)). A working example is [examples/steam](../examples/steam).

**Steam is opt-in and never required.** A game without `steam.appId`, a program without Steam's library, or a
machine without a running Steam client all run the same game with Steam off: every `Steam` call then does nothing
and returns `false`, `0`, `""` or an empty list, so game code needs no `if (Steam.isAvailable())` around its calls.

## What you get

| Feature | Script API |
|---|---|
| The game shows as running in the player's Steam | `steam.appId` in `project.json` |
| Player name and id | `Steam.userName()`, `Steam.userId()` |
| Rich presence (what friends see) | `Steam.setRichPresence(key, value)` |
| Achievements | `Steam.unlockAchievement(name)`, `isAchievementUnlocked`, `clearAchievement` |
| Stats | `Steam.setStat(name, value)`, `getStat`, `storeStats` |
| Leaderboards: post a score, read the top, around you, friends | `Steam.uploadScore`, `Steam.downloadScores` (promises) |
| Steam Cloud files (saves synced between machines) | `Steam.cloudEnabled`, `cloudWrite`, `cloudRead`, `cloudExists`, `cloudDelete`, `cloudFiles()` |
| Lobbies: create, search, join, data | `Steam.createLobby`, `findLobbies`, `joinLobby`, `lobby()`, `lobbies()` |
| What happens in the lobby (players coming and going, data, chat, invites, join requests) | `Steam.takeEvents()` |
| Lobby chat | `Steam.sendLobbyMessage(text)` and `chat` events |
| Invites and "Join Game" | `Steam.inviteToLobby(id)`, `invited` / `joinRequested` / `connectRequested` events, `Steam.launchLobby()`, `Steam.launchConnect()` |
| The Steam overlay | `Steam.openOverlay(dialog)`, `Steam.openInviteDialog()`, `Steam.isOverlayEnabled()`, `overlay` events |
| A multiplayer game over Steam (relayed, no ports to open) | `Network.startSteamServer(...)` and `Network.connect("steam:<id>")` |

From a lobby to a running multiplayer game: [steam-multiplayer.md](steam-multiplayer.md). What is not done yet is at
[the end of this page](#not-done).

## 1. Get an app id

An app id comes from Valve's Steamworks (the partner site). Achievements and stats are defined there too: their API
names are what your scripts pass, and a name Steamworks doesn't know is refused (the call returns `false`). Valve's
Steamworks documentation covers the setup; Platypus only needs the number and, for achievements and stats, the names.

There is deliberately **no default app id**. Running as another game's id puts your lobbies and searches among that
game's real players. Until you have your own, test as Valve's test app (see
[Testing without your own app id](#6-testing-without-your-own-app-id)).

## 2. Turn it on in `project.json`

```json
{
  "name": "mygame",
  "steam": { "appId": 480 }
}
```

`steam` is an object, so more settings can join `appId` later. Steam is on only when it holds a non-zero numeric
`appId`. All of these leave it off: no `steam` key, `false`, `null`, `true`, `{}`, `{"appId": 0}`, `{"appId": "480"}`.

## 3. Put Steam's library where the host finds it

Platypus ships no Valve files. `platypus-app` loads Steam's own library **at run time**, on Windows, Linux and
macOS alike, so a program without it still starts. Take the library from the Steamworks SDK
(`redistributable_bin`) and check Valve's terms before you ship it:

| Platform | File | In the SDK |
|---|---|---|
| Windows | `steam_api64.dll` | `redistributable_bin/win64` |
| Linux | `libsteam_api.so` | `redistributable_bin/linux64` |
| macOS | `libsteam_api.dylib` | `redistributable_bin/osx` |

The host looks, in order, beside the program, in the game's `steam/` folder, in the game folder, then wherever the
system's loader looks. The simplest setup is one file in `<game>/steam/`: dev runs find it there, and
`platypus-build package` copies it beside the exe (see [Shipping](#7-shipping)).

The `steam` feature of `platypus_app` is on by default. To build a host without it, list the other default features
(`--no-default-features --features static-angle,net-debug`; plain `--no-default-features` also drops ANGLE and the
network fault injector). A game that asks for Steam then logs that the build has no Steam support.

## 4. Run

The Steam client must be running, signed in to an account that may run the app id. Then:

```bash
cd tools && cargo run -p platypus_build -- dev ../mygame
```

or `platypus-app mygame` after a build. The log (`Player.log`, and stderr from a terminal) says what happened:

| Log line | Meaning |
|---|---|
| `Steam: connected as app 480` | On. |
| `Steam: not connected (steam_api64.dll not found beside the program or in the game's folders (...))` | The library wasn't found; Steam is off, the game runs. |
| `Steam: not connected (the Steam client is not running (...))` | Start Steam and run again. |
| `Steam: not connected (Steam init failed with code 1: ConnectToGlobalUser failed.)` | Steam refused the id: seen for an id this account has no licence for. |
| `Steam: not connected (the Steam library and client versions differ (...))` | Update the Steam client or use a newer library. |
| `Steam: this build has no Steam support (the `steam` feature)...` | The exe was built without the feature. |

Steam's callbacks run once a frame, on the game thread, and **not while the game is paused in the background**
(`Application.runInBackground` off): a lobby request started just before the window loses focus finishes when it
comes back.

## 5. The script API

`Steam` is a global like `Time` or `Input` (declared in the generated `types/platypus.d.ts`). Steam ids (players and
lobbies) are 64-bit, which a script number cannot hold, so they are **decimal strings**. Lists come back as JSON text.

### Status and player

```ts
Steam.isAvailable();  // true when connected to Steam
Steam.appId();        // the app id the game runs as (0 when off)
Steam.userName();     // "" when off
Steam.userId();       // the 64-bit id as a string, "" when off
```

### Rich presence

```ts
Steam.setRichPresence("status", "In the main menu");   // true when Steam took it
Steam.clearRichPresence();
```

Keys such as `status`, `steam_display` and `connect` are Steam's; what a key does in friends lists is Steamworks'
business. Rich presence does not change the lobby or join anyone: there are no invites yet.

### Achievements and stats

```ts
if (!Steam.isAchievementUnlocked("ACH_WIN_ONE_GAME")) Steam.unlockAchievement("ACH_WIN_ONE_GAME");
Steam.clearAchievement("ACH_WIN_ONE_GAME");   // locks it again: for testing

Steam.setStat("NumGames", Steam.getStat("NumGames") + 1);
Steam.storeStats();                            // stats are sent when stored (and by an unlock)
```

`unlockAchievement` and `clearAchievement` store at once and return whether Steam accepted the name. `getStat`
returns 0 for a stat Steam doesn't know. A whole value is written to an integer stat when the name is one, else to a
float stat.

### Leaderboards

```ts
const r = JSON.parse(await Steam.uploadScore("HIGH_SCORES", 1200, true)) as { changed: boolean; rank: number; previousRank: number };
const top = JSON.parse(await Steam.downloadScores("HIGH_SCORES", "global", 1, 10)) as SteamScore[];
// SteamScore: { rank: number; score: number; userId: string; name: string }
```

- `Steam.uploadScore(board, score, keepBest = true, ascending = false)` returns a promise of JSON
  `{ changed, rank, previousRank }`. With `keepBest` a worse score leaves the stored one alone (`changed` is false);
  without it the score is forced.
- The first call for a name finds the board or creates it: highest first, or lowest first (times) when `ascending`,
  with a numeric display. Define the board in Steamworks if you want other settings.
- Scores are whole numbers: rounded and clamped to a 32-bit integer.
- `Steam.downloadScores(board, range = "global", start = 1, end = 10)` returns a promise of a JSON array. `range` is
  `"global"` (ranks `start` to `end`), `"aroundUser"` (`start` to `end` places around the player, such as `-4` to `5`)
  or `"friends"` (the player and their friends, `start` and `end` ignored).
- Both promises reject with "Steam is not available" when Steam is off, and with Steam's reason when it refuses or
  fails (a board that does not exist for a download, a score it did not take).
- Pass the arguments positionally: an options object for these two functions does not compile yet (a reported
  compiler gap).

- `Steam.uploadScoreWithDetails(board, score, details, keepBest = true, ascending = false)` also keeps up to 64 whole numbers
  with the entry (a lap's splits, the car used); downloaded entries then carry `details` (numbers) and `file` (a handle, 0 for none).
- `Steam.attachScoreFile(board, name)` attaches the player's cloud file `name` (a replay, a ghost) to their entry, shared so others
  can fetch it; it resolves with `{}`. `Steam.downloadScoreFile(file)` takes an entry's `file` and resolves with the file's text.

### Steam Cloud

```ts
if (Steam.cloudEnabled) Steam.cloudWrite("save1.json", JSON.stringify(state));   // true when written
const text = Steam.cloudRead("save1.json");        // "" when there is no such file
Steam.cloudExists("save1.json");  Steam.cloudDelete("save1.json");
const files = JSON.parse(Steam.cloudFiles()) as { name: string; size: number }[];
```

Files are text. Steam keeps a local copy and syncs it itself, so reads and writes are plain calls. `cloudEnabled`
is true when the player's account and the app both have Cloud on. The app's Steamworks settings must give it cloud
quota (bytes and files), or writes fail. It runs over `ISteamRemoteStorage`.

`Steam.cloudWriteBytes(name, data: Uint8Array)` and `Steam.cloudReadBytes(name)` do the same for binary files (a picture, a packed
replay); a missing file reads as empty. `SaveGame` already keeps its slots in Steam Cloud ([platypus-api.md](platypus-api.md)).

### Workshop items

```ts
const items = JSON.parse(Steam.workshopItems()) as {
  id: string; folder: string; size: number; updated: number;
  installed: boolean; needsUpdate: boolean; downloading: boolean }[];
for (const i of items) if (i.installed) Mods.addFolder("workshop:" + i.id, i.folder);
```

The items the player is subscribed to; ids are strings (they don't fit a double). An installed item's files are in `folder`; what a
game does with them is its own (`Mods.addFolder` lays them over the game's assets, [platypus-api.md](platypus-api.md#mods-mods)). Without
Steam the list is empty. It runs over `ISteamUGC` (interface versions v016 to v021, tried newest first). Newer versions add a trailing
`bool includeLocallyDisabled` to the count and list calls; it is always passed, as false. Not run against real Steam.

Publishing and subscribing (promises, rejecting with Steam's reason):

- `Steam.publishWorkshopItem(item, title, description, folder, preview, visibility, note)` makes a new item (`item` ""), or updates
  the one with that id. `folder` holds its files, `preview` is a picture file, `visibility` is `public`, `friends`, `private` or
  `unlisted`, `note` is the change note; empty fields stay as they are. It resolves with JSON `{ id, needsAgreement }`: when
  `needsAgreement` is true the player must accept the Workshop's agreement before others see the item (`Steam.openOverlay` can show it).
- `Steam.publishProgress()` is how far the upload has got, 0 to 1 (1 when nothing is uploading).
- `Steam.subscribeWorkshopItem(id)` / `unsubscribeWorkshopItem(id)` subscribe the player to an item (or drop it) from inside the game;
  Steam downloads or removes the files, and `workshopItems()` lists it once they are there. Both resolve with `{}`.

All of these run over `ISteamUGC` and the leaderboard and Remote Storage flat API, decoded per platform layout; `MemoryBackend` has them,
but they have not run against a real Steam app.

### Lobbies

A lobby is a room of players found through Steam. The calls **start** the work; the result arrives some frames later
and you read it by polling. There is one current lobby: leave it before creating or joining another.

```ts
Steam.createLobby("friends", 4);                 // "public", "friends", "private" or "invisible"; 1 to 250 players
Steam.setLobbyData("mode", "capture");           // the owner only; searches filter on these keys
Steam.setLobbyJoinable(false);                   // the owner only: close it to newcomers
Steam.leaveLobby();

Steam.addLobbyFilter("mode", "capture");         // the lobby's data key must equal the value
Steam.findLobbies();                             // uses the filters added since the last search
Steam.joinLobby(id);                             // an id string from lobbies()
```

| Read | Values |
|---|---|
| `Steam.lobbyStatus()` | `"none"`, `"creating"`, `"joining"`, `"in"`, `"failed"` |
| `Steam.searchStatus()` | `"idle"`, `"searching"`, `"done"`, `"failed"` |
| `JSON.parse(Steam.lobby())` | `{ status, id, owner, maxMembers, members: [{ id, name }], data, error }`; `error` is Steam's reason when `status` is `"failed"` (for example `"access denied"`) |
| `JSON.parse(Steam.lobbies())` | the last search's results: `[{ id, owner, members, maxMembers, data }]` |

`JSON.parse` gives an `any`, which the compiler can't compare or index into yet, so give each parsed value a type:

```ts
interface SteamLobby {
  status: string;
  id: string;
  owner: string;
  maxMembers: number;
  members: { id: string; name: string }[];
  data: Record<string, string>;
  error: string;
}
interface SteamLobbyInfo {
  id: string;
  owner: string;
  members: number;
  maxMembers: number;
  data: Record<string, string>;
}

const lobby = JSON.parse(Steam.lobby()) as SteamLobby;
const results = JSON.parse(Steam.lobbies()) as SteamLobbyInfo[];
```

Visibility: `public` lobbies show in anyone's search of your app id, `friends` ones to the owner's friends, `private`
and `invisible` ones are not searchable (join by id only).

Things seen against real Steam:

- **Search lags the data.** Steam takes a few seconds to publish a lobby (and a data change) to searches: a search
  0.3 s after `setLobbyData` found nothing, one 3 s later found it. Search again after a short wait.
- **You don't see your own friends-only lobby** in your own search.
- **`error: "access denied"`** is what creating a lobby returned when run as an app id that wasn't ours (another game's
  id); run as an app you own, or as Spacewar.

A lobby through a game loop (a component polling once a frame; uses the interfaces above):

```ts
class Matchmaking extends Component {
  private searching = false;

  override onStart() {
    Steam.setRichPresence("status", "Looking for a game");
    Steam.addLobbyFilter("mode", "capture");
    Steam.findLobbies();
    this.searching = true;
  }

  override onUpdate(dt: number) {
    if (this.searching && Steam.searchStatus() === "done") {
      this.searching = false;
      const found = JSON.parse(Steam.lobbies()) as SteamLobbyInfo[];
      if (found.length > 0) Steam.joinLobby(found[0]!.id);
      else Steam.createLobby("public", 4);
    }
    if (Steam.lobbyStatus() === "failed") {
      console.log("lobby failed: " + (JSON.parse(Steam.lobby()) as SteamLobby).error);
    }
  }
}
new GameObject("matchmaking").addComponent(Matchmaking);
```

A lobby only finds and groups players. Moving game state between them is the `Network` namespace
([multiplayer.md](multiplayer.md)), and over Steam it needs no address: the lobby owner's Steam id is enough
(`Network.startSteamServer`, `Network.connect("steam:<id>")`). The whole path, with the alternatives, is
[steam-multiplayer.md](steam-multiplayer.md).

### Events: what happens in the lobby

Instead of polling `lobby()` for changes, read what happened once a frame with `Steam.takeEvents()`: a JSON array,
oldest first, each event delivered once (the queue keeps the newest 512).

```ts
interface SteamEvent {
  type: string;    // see the table; only the fields of that type are present
  lobby: string;
  user: string;
  name: string;
  reason: string;
  text: string;
  member: string;
  from: string;
  friend: string;
  connect: string;
  active: boolean;
}

const events = JSON.parse(Steam.takeEvents()) as SteamEvent[];
for (const e of events) {
  if (e.type === "memberJoined") console.log(e.name + " joined");
  else if (e.type === "chat") console.log(e.name + ": " + e.text);
}
```

| `type` | Fields | When |
|---|---|---|
| `memberJoined` | `lobby`, `user`, `name` | another player entered the lobby (you are not told about your own arrival) |
| `memberLeft` | `lobby`, `user`, `name`, `reason` | a player is gone: `reason` is `"left"`, `"disconnected"`, `"kicked"` or `"banned"` |
| `lobbyData` | `lobby`, `member` | the lobby's data changed (`member` is `""`), or one member's did; read `lobby()` again |
| `chat` | `lobby`, `user`, `name`, `text` | a chat message arrived, yours included |
| `invited` | `from`, `lobby` | a friend invited you to a lobby |
| `joinRequested` | `lobby`, `friend` | you accepted an invite, or chose "Join Game" on a friend in a lobby, while the game runs |
| `connectRequested` | `friend`, `connect` | you chose "Join Game" on a friend whose rich presence `connect` is set |
| `overlay` | `active` | the Steam overlay opened or closed |

Only the lobby you are in produces member, data and chat events (Steam also sends those for the lobbies a search
found). A joining player is told who is already in with `lobby().members`, then of later changes by events.

### Chat

```ts
Steam.sendLobbyMessage("ready when you are");   // true when it was sent: you must be in a lobby
```

A message reaches every player in the lobby as a `chat` event, the sender's own included (Steam echoes it back; the
game's chat window can just draw what it receives). Steam allows about 4000 bytes a message.

### Invites and joining from friends

```ts
Steam.inviteToLobby(friendId);   // the friend's Steam shows the invite: false if you are not in a lobby
```

There are three ways a friend ends up in your lobby, and each gives the game one thing to react to:

| The friend... | The game is running | The game is not running |
|---|---|---|
| accepts your invite | an `invited` event, then `joinRequested` when they accept | Steam starts the game with `+connect_lobby <id>`: `Steam.launchLobby()` |
| chooses "Join Game" on you in their friends list (you set rich presence `connect`) | a `connectRequested` event with your `connect` text | Steam starts the game with `+connect <text>`: `Steam.launchConnect()` |

The game decides what to do: `joinRequested` and `launchLobby()` give a lobby id for `Steam.joinLobby`, a
`connect` text is whatever the game put there (a lobby id, a room name).

```ts
// At start: a game launched from an invite joins that lobby.
const launched = Steam.launchLobby();
if (launched !== "") Steam.joinLobby(launched);

// Every frame: a running game is asked to join.
for (const e of JSON.parse(Steam.takeEvents()) as SteamEvent[]) {
  if (e.type === "joinRequested") Steam.joinLobby(e.lobby);
}
```

### The overlay

```ts
Steam.openOverlay("Friends");      // "Friends", "Community", "Players", "Settings", "Achievements", "Stats"
Steam.openInviteDialog();          // Steam's own dialog to invite friends to the current lobby
Steam.isOverlayEnabled();          // false when Steam did not start the game
```

The overlay only exists when Steam started the game (from the library, or added there as a non-Steam game); run
from a terminal or an editor it is off, and the calls return `false` and open nothing, so a game offers its own
invite button either way. `overlay` events say when it opens and closes (a game may pause on them).

## 6. Testing without your own app id

Valve's **Spacewar** (app id **480**) is the test app for exactly this: any Steam account can run it, and it has
sample achievements (such as `ACH_WIN_ONE_GAME`) and stats. Platypus was checked against it (connect, rich presence,
a lobby created, found, joined and left, an achievement unlocked and locked again). Because every developer shares it:

- put a random value in your lobby data and filter your searches on it, so you only find your own lobby;
- prefer `friends` or `private` lobbies, and keep public ones to a few seconds;
- lock test achievements again (`clearAchievement`): they stay on your account;
- you show as "Spacewar" in your Steam status while the game runs.

[examples/steam](../examples/steam) is a small UI with a button per feature. It is inert as shipped (its `project.json`
has no `steam`); add `"steam": { "appId": 480 }` (or your own id) and put the library in `examples/steam/steam/`.

## 7. Shipping

`platypus-build package <game>` copies the library for the exe's platform beside the exe when `project.json` has
`steam.appId`, from the first of: `--steam-library <file>` (an error if it doesn't exist), `<game>/steam/`, the game
folder, the folder of the host program. A Steam game with no library found is still packaged, with a warning that says
where to put it (the game then runs with Steam off); a game without `steam` gets none. Ship the library with the
exe, along with `THIRD-PARTY-NOTICES.md`. Valve's terms for the library are yours to read: Platypus doesn't ship or
fetch it. See [platypus-build.md](platypus-build.md).

## How it works

```
 script      Steam.createLobby / takeEvents / sendLobbyMessage ...   Network.startSteamServer / connect("steam:..")
   |                  (steam.rs, steam_events.rs)                              (network.rs, net_host.rs, net_steam.rs)
 Backend     the trait the namespace talks to; none installed = all no-ops          |
   |                                                                       SteamTransport  (transport.rs)
 SteamBackend  lobbies as pending calls, callbacks as events (lib.rs, events.rs)        |
   |                                                                       Wire  (sockets.rs: the real calls)
 Hub         one loaded library, one callback stream, claimed by whoever owns each (hub.rs)
   |
 Api         the library loaded with libloading, our own table over its flat C API (api.rs)
```

- The namespace holds a `Backend` per thread. `MemoryBackend` (`steam_memory.rs`) is an in-process stand-in the tests
  use; backends in one `MemoryWorld` are different players in the same fake Steam, so a lobby with a second member,
  chat, invites and ownership hand-over are tested without a second account.
- `Api` loads `steam_api64.dll` / `libsteam_api.so` / `libsteam_api.dylib`, calls `SteamAPI_InitFlat`, and uses
  Steam's **manual callback dispatch** (`SteamAPI_ManualDispatch_*`) to collect what comes back: the results of
  asynchronous calls (create, join, search) and Steam's own callbacks (a player entering the lobby, a chat message).
  Nothing links to Steam at build time, which is why a missing library only turns Steam off.
- Leaderboard calls are requests: the backend gets a request id, the script a promise (`steam_scores.rs`). `steam::pump`
  takes the answers after `Backend::pump` and settles the promises outside the backend's borrow. In `platypus_steam`
  (`scores.rs`) one request may chain two calls: `FindOrCreateLeaderboard`, then `UploadLeaderboardScore` or
  `DownloadLeaderboardEntries`. Results are decoded from bytes with `pack(8)` on Windows and `pack(4)` elsewhere
  (`M11-STM-03`). The functions are looked up on first use, so an older library only loses these calls.
- `MemoryBackend` shares leaderboards between the players of one `MemoryWorld`, keeps cloud files per player, and
  delivers answers on the next pump.
- The `Hub` runs that dispatch loop once per frame, from whichever of the lobby backend or a transport polls first, and
  hands each callback to its owner: connection-status callbacks to the transport that owns the connection, the rest to
  the lobby backend.
- Callback and result structs are decoded from bytes by offset (`events.rs`, `api::lobby_created`,
  `sockets::decode_status`). The lobby and friends callbacks sit at the same offsets everywhere; the large
  connection-info inside the connection-status callback starts at byte 8 on Windows and byte 4 elsewhere, measured
  from the SDK's own bindings for each (`M8-STM-11`, `M8-STM-25`, `M8-STM-27`).
- `SteamTransport` is a `platypus_net` `Transport` over the sockets: it listens on a virtual port or connects to a Steam
  id, tags each message with its channel (as the QUIC transport tags its datagrams), accepts incoming connections as
  Steam announces them, and delivers a connection's last messages before telling the host it is gone. All its Steam
  calls go through the `Wire` trait, so its logic is tested on a fake wire and the real calls are checked against
  Steam separately.
- The app id goes to Steam through the `SteamAppId` environment variable, set once at start-up.

## Not done

- **Linux and macOS** have not been run. The library lookup, the byte layouts and the sockets calls are written from the
  SDK's headers and bindings for them (and the offsets that differ are tested for both layouts), but Steam, the
  loader and the transport have only run on Windows.
- **Checked with one account.** A lobby with a second member, chat between two players, an invite arriving and a
  "Join Game" request are tested on the in-memory world, not on the real Steam: it needs two accounts. The same
  player's own lobby, own chat message, own data change and a connection to their own Steam id are checked for real.
- **Leaderboards (details, attached files), Cloud (bytes) and Workshop publishing and subscribing** have not run against a real Steam app: they need the game's own app id with a
  leaderboard configured (Spacewar has none for you), and cloud quota in its Steamworks settings.
- **The overlay** is checked only to be off when Steam did not start the game; whether it draws over Platypus's
  renderers, and the invite dialog, are not.
- **Who connected.** The transport knows each peer's Steam id (`SteamTransport::steam_id`, in Rust) but scripts cannot
  ask yet, so a server over Steam cannot check from script that a connecting player is in its lobby. Anyone who knows
  the server's Steam id and virtual port can try to connect (the session's player limit still applies); closing the
  lobby with `setLobbyJoinable(false)` does not stop that.
- **Messages over 512 KiB** are refused over Steam (QUIC allows 16 MiB).
- **WebRTC**: `Network.startWebRtcServer` / `Network.connect("webrtc:<Steam id>")` work between players of one lobby, signalled through lobby chat; not checked across routers or with two real accounts, no STUN by default; voice chat is the `Voice` namespace ([multiplayer.md](multiplayer.md#voice-chat)) (see [steam-multiplayer.md](steam-multiplayer.md#path-c-webrtc)).
- A **`--headless` dedicated server** over Steam has not been tried.

## Tests

`M11-STM-01..03` in [TESTS.md](../TESTS.md): leaderboards over `MemoryBackend` (01), Cloud files (02) and the decoding
of Steam's leaderboard results (03); `M11-STM-04` the Workshop list over `MemoryBackend`. `examples/steam` has buttons for posting a score, the top five, a cloud save and a load.

`M8-STM-01..43` in [TESTS.md](../TESTS.md): the namespace with no backend and with `MemoryBackend` (01 to 05, 24), lobby
kinds and result decoding (07, 10 to 12), the `project.json` rules (09), the packaging step (13, 14), events and the
shared in-memory world (15 to 23), callback decoders (25), the sockets and the transport on a fake wire (27 to 40), the
`Network` addresses (42). Against the real Steam client, manual (they need Steam running, its library on the path and
`PLATYPUS_STEAM_APP_ID`): 08 (connect), 26 (lobby events and chat), 41 and 43 (the transport and a full session):

```bash
PLATYPUS_STEAM_APP_ID=480 cargo test -p platypus_steam -- --ignored --nocapture --test-threads=1
```

