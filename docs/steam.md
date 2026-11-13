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
| Lobbies: create, search, join, data | `Steam.createLobby`, `findLobbies`, `joinLobby`, `lobby()`, `lobbies()` |

Not done yet (see [the end of this page](#not-done)): Steam networking as a `platypus_net` transport, lobby chat and
invites, the overlay.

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
([multiplayer.md](multiplayer.md)); today the two are separate, so a game gives the joined players an address (for
example in lobby data) and connects them with `Network`.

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
 script      Steam.createLobby / lobby() / unlockAchievement ...          (steam.rs, thread-local state)
   |
 Backend     the trait the namespace talks to; none installed = all no-ops (steam.rs)
   |
 host        steam_host::start (project.json) / pump (each frame) / shutdown   (platypus_app)
   |
 SteamBackend  lobbies as pending calls, results decoded each pump          (platypus_steam/lib.rs)
   |
 Api         the library loaded with libloading, our own table over its flat C API (api.rs)
```

- The namespace holds a `Backend` per thread. `MemoryBackend` (in `steam.rs`) is an in-process stand-in that the tests use.
- `Api` loads `steam_api64.dll` / `libsteam_api.so` / `libsteam_api.dylib`, calls `SteamAPI_InitFlat`, and uses
  Steam's **manual callback dispatch** (`SteamAPI_ManualDispatch_*`) to collect the results of asynchronous calls
  (create, join, search). Nothing links to Steam at build time, which is why a missing library only turns Steam off.
- Result structs are decoded from bytes by offset because Steam packs them to 4 bytes off Windows and aligns them
  on Windows (`api::lobby_created` and friends, `M8-STM-11`).
- The app id goes to Steam through the `SteamAppId` environment variable, set once at start-up.

## Not done

- A Steam relay `Transport` for `platypus_net` (Steam networking sockets).
- Lobby chat, invites, joining from a friend's rich presence (`connect`), the overlay.
- Lobby member events: the script polls `lobby()`; there are no callbacks.
- Linux and macOS: the library code and struct layouts are written for them but have not been run there.
- Checked only with a single player: lobbies with a second member are untested.

## Tests

`M8-STM-01..14` in [TESTS.md](../TESTS.md): the namespace with no backend and with `MemoryBackend` (01 to 05), lobby
kinds and result decoding (07, 10 to 12), the `project.json` rules (09), the packaging step (13, 14). `M8-STM-08`
is manual: with the Steam client running and your own app id,
`PLATYPUS_STEAM_APP_ID=<id> cargo test -p platypus_steam -- --ignored`.
