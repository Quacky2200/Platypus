# From a Steam lobby to a multiplayer game

A Steam lobby finds and groups players. The `Network` namespace ([multiplayer.md](multiplayer.md)) carries the game
between them. This page is the bridge: what the players need to know to connect, three ways to give it to them, and
what changes under Proton and without Steam networking. The lobby calls themselves are in [steam.md](steam.md).

| | **A. Steam relay** | **B. Direct QUIC** | **C. WebRTC** |
|---|---|---|---|
| What a guest needs | the host's Steam id | the host's `ip:port#fingerprint` | n/a |
| Ports to open | none: Steam relays or finds a path | a UDP port forwarded on the host | n/a |
| Needs Steam running | yes | no (a lobby is optional) | n/a |
| In Platypus today | **works**, checked on real Steam with one account | **works** (the existing transport) | **data channels for scripts only**, no `Network` transport yet |
| Under Proton | expected to work, not tried | expected to work, not tried | n/a |

**Start with A.** It is the only one where the lobby alone is enough: the lobby already says who the host is.

## Path A: Steam relay

The host runs a `Network` server **over Steam** (`Network.startSteamServer`); guests connect to the host's Steam id
(`Network.connect("steam:<id>")`). Steam finds a path (direct when it can, through its own relay network when it
can't: Valve's networking sockets), so nobody forwards a port or shares an address. The game's replication, RPCs and events are exactly the QUIC ones.

The flow, host and guests:

1. **Host** creates the lobby (`Steam.createLobby("friends", 4)`) and waits for `lobbyStatus() === "in"`.
2. Players join (search, invite, "Join Game"): the lobby UI shows them from `memberJoined` events and `lobby().members`.
3. **Host** presses Start: `Network.startSteamServer(0, 4, 30)` (virtual port 0, up to 4 players, 30 ticks a second).
4. The app answers with a `listening-steam` network event once the server is up. **Host** then publishes it in the
   lobby: `Steam.setLobbyData("server", Steam.userId())` and `Steam.setLobbyData("state", "playing")`.
5. **Guests** see a `lobbyData` event, read `data.state === "playing"`, and call
   `Network.connect("steam:" + data.server, name)`. A guest who joins a lobby that is already playing does the same
   at once.
6. Both sides wait for the `Network` events: `connected` (guest), `joined` (host), or `rejected` / `error` /
   `disconnected`.
7. The lobby stays: chat, invites and the friends list keep working while the game runs.

Put the server's id in lobby data (`server`), not "the lobby's owner": ownership moves to another member when the
owner leaves, but the game server lives and dies with the machine that started it.

```ts
const SEP = "\u001f";

// The shapes of Steam.takeEvents() and Steam.lobby() are in steam.md ("Events" and "Lobbies").
interface SteamEvent { type: string; lobby: string; user: string; name: string; reason: string; text: string; friend: string }
interface SteamLobby { status: string; id: string; owner: string; data: Record<string, string>; members: { id: string; name: string }[] }

function networkEvents(): string[][] {
  const text = Network.takeEvents();
  if (text === "") return [];
  return text.split("\n").map((line) => line.split(SEP));
}

class Match extends Component {
  private connecting = false;

  override onStart() {
    // A game started from an invite joins that lobby; otherwise this player hosts one.
    const launched = Steam.launchLobby();
    if (launched !== "") Steam.joinLobby(launched);
    else Steam.createLobby("friends", 4);
  }

  /** The host's Start button. */
  startGame() {
    Network.startSteamServer(0, 4, 30);
  }

  override onUpdate(dt: number) {
    for (const e of JSON.parse(Steam.takeEvents()) as SteamEvent[]) {
      if (e.type === "joinRequested") Steam.joinLobby(e.lobby);        // a friend's "Join Game"
      else if (e.type === "chat") console.log(e.name + ": " + e.text);
      else if (e.type === "memberJoined") console.log(e.name + " joined the lobby");
      else if (e.type === "memberLeft") console.log(e.name + " left (" + e.reason + ")");
    }

    for (const f of networkEvents()) {
      const kind = f[0] ?? "";
      if (kind === "listening-steam") {
        // The server is up: tell the lobby where the game is.
        Steam.setLobbyData("server", Steam.userId());
        Steam.setLobbyData("state", "playing");
      } else if (kind === "rejected" || kind === "error" || kind === "disconnected") {
        console.log("network: " + f.join(" "));
        this.connecting = false;     // back to the lobby; the host may start again
      } else if (kind === "connected") {
        console.log("in the game");
      }
    }

    // A guest in a lobby that is playing connects to the server it names.
    const lobby = JSON.parse(Steam.lobby()) as SteamLobby;
    if (lobby.status === "in" && Network.role() === "none" && !this.connecting) {
      const server = lobby.data["server"] ?? "";
      if (lobby.data["state"] === "playing" && server !== "" && server !== Steam.userId()) {
        this.connecting = true;
        Network.connect("steam:" + server, Steam.userName());
      }
    }
  }
}
new GameObject("match").addComponent(Match);
```

What the host sees depends on the game; [examples/net-arena](../examples/net-arena) is a complete networked game
(`--host` plays as player 0). Only the address changes when a game moves from QUIC to Steam: its `connect` and
`startServer` calls become `connect("steam:<id>")` and `startSteamServer`.

**Ending the game.** The host calls `Network.disconnect()` and sets `state` back to `"lobby"`; guests see
`disconnected`, drop back to the lobby UI and stay in the lobby, which a new game can start from. If the host's
machine goes away, guests see `disconnected` too (with Steam's `Error(..)` note, or `TimedOut`, after a while) and the
lobby is handed to another member, who can start a server of their own and publish its `server` id.

**Letting nobody else in.** The lobby's own limit (`createLobby(.., 4)`) bounds the lobby, and the server's
`maxPlayers` bounds the game. Steam does not stop another Steam user who knows the host's id from trying the
connection, and scripts cannot yet ask who connected ([steam.md](steam.md#not-done)); keep the id in lobby data
rather than in anything public, and treat the player limit as the limit.

**Checked on real Steam** (one account, as Valve's test app 480): a server and a client in one process connecting to
the same Steam id, data on every channel, the goodbye arriving before the disconnect, and a full session handshake.
**Not checked on real Steam:** two accounts, so a guest on another machine and Steam's relays carrying real
traffic; those are the behaviours of Steam itself, the same ones every game using Steam networking relies on.

## Path B: direct QUIC (without Steam networking)

This is the transport Platypus had before Steam, and it still works with or without Steam. The host listens on a UDP
port (`Network.startServer(7777, 4)`), the server's `listening` event gives `port` and a certificate `fingerprint`,
and a guest connects to `host:port#<fingerprint>` (a loopback address needs no fingerprint).

With a lobby, the address goes in lobby data instead of `server`:

```ts
// host, when the `listening` event arrives (fields: port, fingerprint)
Steam.setLobbyData("addr", myAddress + ":" + port + "#" + fingerprint);
// guest
Network.connect(lobby.data["addr"] ?? "", Steam.userName());
```

What Steam does **not** give you is `myAddress`: it never shares a player's IP, and QUIC here has no NAT traversal.
So this path suits a LAN (the host's LAN address), a dedicated server (its operator publishes the address in lobby
data), and a host who has forwarded the UDP port and knows their public address. For players behind home routers,
use Path A.

## Path C: WebRTC

**A `Network` transport over WebRTC data channels exists, signalled through the Steam lobby.** `platypus_net_webrtc`
is a `platypus_net::Transport` with four negotiated data channels per peer (ids 0..3: `Unreliable`,
`UnreliableSequenced`, `Reliable`, `ReliableUnordered`). The offer, answer and ICE candidates go through a
`Signaller`; `LobbySignaller` carries them as lobby chat `rtc:<to>:<json>`, addressed to one player by Steam id
(`MemoryHub` does it in tests). `platypus_app`'s `net_webrtc.rs` wires it in: `Network.startWebRtcServer(maxPlayers?,
tickRate?)` (event `listening-webrtc` with the host's Steam id) and `Network.connect("webrtc:<Steam id>")`. Both
players must be in one Steam lobby. Chat starting with `rtc:` is taken by `platypus_engine_api::steam_events`
(`take_signals`, `SIGNAL_PREFIX`) before scripts see lobby messages. The `webrtc` feature of `platypus_app`
(on by default) gates it; `PLATYPUS_STUN` takes comma-separated STUN URLs and `PLATYPUS_WEBRTC_LOOPBACK=1` keeps
WebRTC on the loopback interface. Tests `M8-RTC-10..21` (all four channels, a session handshake, the chat
diversion, and two players in a Steam memory lobby connecting end to end).

Limits: no STUN server is used by default, so only the same network or a forwarded UDP port works until
`PLATYPUS_STUN` is set; it has not been checked across real routers or with two real Steam accounts; voice chat
is a separate layer over the host's messages (`Voice`, [multiplayer.md](multiplayer.md#voice-chat)). Games can also open data channels themselves
(`new RTCPeerConnection()`, `createDataChannel(..)`, test `M8-RTC-02`) through web-ui's `web_api`. Path A needs none
of this, because Steam already is the signalling and the relay.

## Without any `Network` at all: the lobby as the channel

A turn-based or party game can run on the lobby alone: shared state in lobby data (written by the owner,
`lobbyData` events say when to re-read it) and moves as chat messages (`sendLobbyMessage`, up to about 4000 bytes,
every member gets every message, sender included). It needs no server and no ports, and it is not for real time: a
move arrives as fast as Steam's lobby service delivers a chat message, with no sequencing, loss handling or
prediction. Lobby data changes can take a few seconds to show in a *search* ([steam.md](steam.md#lobbies)); members
already in the lobby hear about them as events.

## Proton, Steam Deck and Linux

None of this has been run on Linux or under Proton: Platypus has only been run on Windows. What follows is what the
design implies, so you know where to look first.

- **A Windows build under Proton** (what Steam Play runs on Linux and the Steam Deck). `steam_api64.dll` sits beside the
  exe as on Windows (`platypus-build package` puts it there) and is loaded inside Proton, which connects Windows
  games to the Linux Steam client. Steam's lobbies, networking sockets, relay, overlay and `+connect_lobby` launches
  are Steam's own features and are available to games under Proton generally, so Path A should work unchanged. This
  is the route to try first, because it needs no Linux build of Platypus.
- **Path B under Proton** is plain UDP through Wine's sockets; the forwarded port is a property of the host's network.
- **A native Linux build** needs `libsteam_api.so` beside the binary (or in the game's `steam/` folder) and a
  `platypus-app` built for Linux. The loader, the byte layouts for the callbacks and the sockets, and the launch
  arguments are written for it (and the one layout that differs between Windows and Linux is tested for both,
  `M8-STM-27`), but it has not been run.
- **Mixed lobbies** (Windows, Proton and native Linux players together): nothing in the transports depends on the
  platform, and the session checks the schema and version on connect, so a mismatch is a clean `rejected`. It has not
  been tried.
- **The overlay** under Proton is Steam's to provide; whether it draws over Platypus's renderers is untested on any
  platform ([steam.md](steam.md#not-done)).

## When it does not connect

| You see | Probably |
|---|---|
| `error` event: `Steam is not connected` | `steam.appId` is missing from `project.json`, the library was not found, or Steam is not running: the log's `Steam:` line says which ([steam.md](steam.md#4-run)) |
| `error` event: `steam:<Steam id>: ... is not a Steam id` | the `server` value in lobby data is empty or not a number: read it from `lobby().data`, after `lobbyData` says it changed |
| the guest stays "connecting" | the host has not started `startSteamServer` yet, or started it on another virtual port: `steam:<id>:<port>` names a non-zero one |
| `disconnected` with an `Error(..)` reason | Steam's own note on why the path ended; it is in the event |
| `rejected` `schema` / `version <v>` | the two sides defined their classes in a different order, or run different versions ([multiplayer.md](multiplayer.md#schema-and-wire-format)) |
| `rejected` `full` | the server's `maxPlayers` is reached |
| `lobbyStatus() === "failed"` and `lobby().error` | Steam's reason for the lobby call, for example `access denied` for an app id that is not yours |

Over Steam, `Network.connect` returns at once and the result arrives as events, as with QUIC; the first connection can
take a moment while Steam reaches its relay network.
