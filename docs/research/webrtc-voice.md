# WebRTC voice (step 3)

Status: design. Steps 1 and 2 (the data channels, `docs/steam-multiplayer.md` "Path C") are on `main`.

## Goal

Voice chat between the players of a `Network.startWebRtcServer` / `Network.connect("webrtc:<id>")` session:
each player's microphone goes to the others, and each remote voice plays through Platypus's own mixer, so
it can be positional (proximity chat), ducked, muted per player and put on a bus.

## What exists

- web-ui: microphone capture (`web_api_usermedia::microphone::open` gives a `web_api_mediastream::Track`),
  `Track::audio_reader` (interleaved f32 samples, any rate), `Track::push_audio`, and Opus
  (`crates/opus`: `Encoder` / `Decoder` over libopus; needs `OPUS_SRC`, see below). Its WebRTC layer
  (`web_api_webrtc::media`: `Sending`, `receive`, `engine()`) is tied to its own `PeerShared`, task feed and
  runtime, so Platypus does not reuse it; it reuses the pieces under it (`opus`, `mediastream`, `usermedia`) and
  follows its numbers (Opus payload type 111, 48 kHz, 20 ms frames, VoIP application, 64 kbit/s, in-band FEC,
  5 % expected loss).
- `platypus_net_webrtc`: one `RTCPeerConnection` per peer with four negotiated data channels, its own tokio
  runtime. The transport already signals through the lobby chat.
- `platypus_audio`: the kira mixer with spatial emitters. It has no live-stream source yet.

## Design

1. **One connection, an audio m-line from the start.** When voice is on, each `run_peer` adds an Opus
   audio transceiver (`sendrecv`) before the first offer is made, so no renegotiation is needed. A game that
   does not ask for voice gets today's data-only SDP (a mic is never opened unasked).
2. **Send:** a `VoiceSend` thread reads the mic track through an `AudioReader`, resamples to 48 kHz mono,
   encodes 20 ms frames, and writes them to a `TrackLocalStaticSample` per peer. Voice-activity gating (silence
   frames are not sent) and push-to-talk (`set_enabled`) sit in front of the encoder. One encoder, its packets
   cloned to every peer.
3. **Receive:** `on_track` starts a task per remote track: depacketised Opus is decoded (FEC / PLC on gaps)
   into a jitter buffer (about 60 ms) and pushed into a per-player `Track` (`push_audio`).
4. **Playback:** `platypus_audio` gets a live-stream source fed by an `AudioReader`, played on the voice bus
   or an emitter. The game attaches a player's voice to a `GameObject` for positional sound; unattached it is
   2D.
5. **Rust owns it, scripts hold ids:** the script surface is player ids and numbers only.

## Script API (decision needed)

Recommended: a native namespace `Voice`: `Voice.start(options?)` / `stop()`, `setMuted(bool)`, `setPushToTalk(bool)`,
`speaking(player)` (voice activity), `setVolume(player, v)`, `attach(player, gameObject)`, `inputDevices()` /
`setInput(id)`, `inputGain`. Events: `speaking` / `silent` per player.

Alternative: expose only the web APIs (`getUserMedia`, `RTCPeerConnection` tracks) and let games wire signalling and
playback. Least Platypus code, but games would run their own connections beside `Network`'s.

## Build requirement

`web-ui`'s `opus` crate builds Firefox's libopus from `OPUS_SRC`. On this machine:
`OPUS_SRC='C:\Users\quack\Desktop\ffvpx-src\gecko\media\libopus'` (verified: `cargo test -p opus` passes). It must be
set for every build that includes voice; without it the `voice` feature reports "no Opus" at start-up instead of
failing the build. The feature is off by default (the extra source and notice, `THIRD-PARTY-NOTICES.md`: BSD-3-Clause).

## Tests

- Opus round trip through the transport over loopback with a sine: the receiver's samples have the sender's
  frequency (no microphone needed: a test `Track` fed with `push_audio`).
- Gating and push-to-talk send nothing while silent; a gap is concealed, not a click.
- Two threads over the in-memory lobby (as `M8-RTC-21`), voice on both, each hears the other's sine.

## Not covered

Echo cancellation and noise suppression (a microphone near speakers will echo; headphones assumed), group
mixing on the server (each player sends to each other directly: fine to about 8 players), TURN relays.
