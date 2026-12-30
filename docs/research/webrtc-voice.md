# Voice chat (built)

Status: done (2026-11-17), except the checks listed under "Not covered". The user guide is `docs/multiplayer.md`
"Voice chat".

## Goal

Voice chat between the players of a `Network` session: each player's microphone goes to the others, and each
remote voice plays through Platypus's own mixer, so it can be positional (proximity chat), muted per player and
put on a bus.

## What was dropped, and why

The first plan was one WebRTC media track (an Opus audio m-line) per peer connection. It does not work for a star
topology: a client connects only to the server, so a track can carry only the server's view, never another
client's voice. Relaying would have meant decoding and re-encoding on the server or building an SFU. Voice instead
rides the host's own messages, which also makes it work over QUIC, Steam networking and WebRTC alike.

## Design

- **`platypus_voice`** (`Voice`): microphone samples (`push_input(rate, channels, samples)`) become 48 kHz mono,
  pass a gate (RMS 0.004 with a 12-frame hangover, push-to-talk through `set_transmit`, `set_muted`,
  `set_input_gain`), and are encoded as 20 ms Opus VoIP frames at 32 kbit/s with in-band FEC. `take_outgoing()`
  hands the packets to the host. `receive(speaker, packet)` decodes into a per-speaker buffer (at most 0.5 s),
  `read(speaker, out)` drains it; per-speaker volume and mute apply on read.
- **Transport** (`platypus_net::NetHost`): `send_voice(packet)` and `NetEvent::Voice { speaker, bytes }`. A client
  sends `[0x22, opus]` on `Channel::UnreliableSequenced` to the server; the server relays
  `[0x22, speaker varint, opus]` to the other players (never back to the speaker) and reports it to its own game.
  The server's own voice goes to everyone as speaker 0. Watchers are not relayed. Packets over `MAX_VOICE_PACKET`
  (400 bytes) are not sent.
- **Script API** (`platypus_engine_api::voice`, namespace `Voice`): `start`, `stop`, `isActive`, `lastError`,
  `setMuted`, `isMuted`, `setTransmit` (push to talk), `setInputGain`, `isSpeaking(player)`, `isSelfSpeaking`,
  `setVolume(player, v)`, `setPlayerMuted`, `attach(player, emitter)`, `detach`. Scripts hold player ids and
  numbers only. `network::update` moves packets in and out and drops a leaver's buffer.
- **Audio**: `LiveFeed::set_tap` / `clear_tap` (blocks pushed to a feed also go to a callback; the microphone feeds
  voice from there) and `Mixer::play_live`. `platypus_app/src/voice_host.rs` opens the default microphone, plays
  each speaker as mixer instance `0x7f000000 + player` (opening the mixer if the game plays no sound), and routes it
  to the emitter or bus given to `attach`.

## Build requirement

web-ui's `opus` crate builds Firefox's libopus, which it fetches into web-ui's git-ignored `ext/` on the first
build (`OPUS_SRC` names another `media/libopus` folder; web-ui `docs/building.md`). Without the source
`Voice.start` / `Voice::new` report "no Opus" instead of the build failing. Licence: BSD-3-Clause
(`THIRD-PARTY-NOTICES.md`).

## Tests

`M8-VOX-01..05` (codec, gate, push-to-talk, buffers, garbage, gain), `07..08` (script namespace), `09` (relay),
`10` (mixer hand-off), `11` manual (real devices). See `TESTS.md`.

## Not covered

- A real microphone and speakers (no automated test can).
- Echo cancellation and noise suppression (headphones assumed).
- Packet-loss concealment: a lost packet is a gap.
- Proximity or team filtering on the server: each voice goes to all other players; positional playback is done by
  the receiver with `attach`.
- Microphone device choice, TURN relays, webcam (would need web-ui media tracks).
